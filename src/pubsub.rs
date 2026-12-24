//! Receives live updates about channels and drops from Twitch.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use futures_util::{SinkExt, StreamExt};
use rustls_platform_verifier::ConfigVerifierExt;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, sleep, sleep_until, timeout};
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{Connector, MaybeTlsStream, WebSocketStream, client_async_tls_with_config};

use crate::events::{Event, Events};
use crate::util::{Backoff, random_string};

pub const MAX_SOCKETS: usize = 8;
pub const TOPICS_PER_SOCKET: usize = 50;
/// Topics that Twitch accepts in a single message.
const TOPICS_PER_MESSAGE: usize = 20;
const PING_INTERVAL: Duration = Duration::from_secs(3 * 60);
const PONG_TIMEOUT: Duration = Duration::from_secs(10);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(20);

type Topics = BTreeSet<String>;
type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// An update for a topic, like "video-playback-by-id.1234".
#[derive(Debug)]
pub struct Update {
    pub topic: String,
    pub message: Value,
}

#[derive(Debug, Clone)]
pub struct Config {
    pub url: String,
    pub token: String,
    pub proxy: String,
}

struct Connection {
    topics: watch::Sender<Topics>,
    connected: watch::Receiver<bool>,
    task: JoinHandle<()>,
}

impl Drop for Connection {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// Spreads the topics over as many connections as needed.
pub struct PubSub {
    config: Config,
    connections: Vec<Connection>,
    updates: mpsc::UnboundedSender<Update>,
    events: Events,
    reported: Option<(usize, usize)>,
}

/// Assigns topics to connections, while moving as few of them as possible.
fn assign(current: &[Topics], wanted: &Topics) -> Vec<Topics> {
    let mut sockets: Vec<Topics> =
        current.iter().map(|topics| topics.intersection(wanted).cloned().collect()).collect();
    let mut missing: Vec<String> = wanted
        .iter()
        .filter(|topic| !sockets.iter().any(|s| s.contains(*topic)))
        .cloned()
        .collect();
    // stop the last connections if the others have enough room for everything
    while sockets.len() > wanted.len().div_ceil(TOPICS_PER_SOCKET) {
        missing.extend(sockets.pop().unwrap_or_default());
    }
    let mut missing = missing.into_iter();
    for index in 0..MAX_SOCKETS {
        if missing.len() == 0 {
            break;
        }
        if index == sockets.len() {
            sockets.push(Topics::new());
        }
        let room = TOPICS_PER_SOCKET - sockets[index].len();
        sockets[index].extend(missing.by_ref().take(room));
    }
    if missing.len() > 0 {
        log::error!("There are {} topics too many", missing.len());
    }
    sockets
}

impl PubSub {
    pub fn new(config: Config, updates: mpsc::UnboundedSender<Update>, events: Events) -> Self {
        Self { config, connections: Vec::new(), updates, events, reported: None }
    }

    pub fn set_topics(&mut self, wanted: &Topics) {
        let current: Vec<Topics> =
            self.connections.iter().map(|c| c.topics.borrow().clone()).collect();
        let assigned = assign(&current, wanted);
        self.connections.truncate(assigned.len());
        for (index, topics) in assigned.into_iter().enumerate() {
            match self.connections.get(index) {
                Some(connection) if *connection.topics.borrow() == topics => {}
                Some(connection) => drop(connection.topics.send(topics)),
                None => self.connections.push(self.connect(index, topics)),
            }
        }
        self.report();
    }

    fn connect(&self, index: usize, topics: Topics) -> Connection {
        let (topics, topics_receiver) = watch::channel(topics);
        let (connected_sender, connected) = watch::channel(false);
        let task = tokio::spawn(run(
            index,
            self.config.clone(),
            topics_receiver,
            connected_sender,
            self.updates.clone(),
        ));
        Connection { topics, connected, task }
    }

    /// Tells the user interface about the state of the connections, if it changed.
    pub fn report(&mut self) {
        let connected = self.connections.iter().filter(|c| *c.connected.borrow()).count();
        let topics = self.connections.iter().map(|c| c.topics.borrow().len()).sum();
        if self.reported != Some((connected, topics)) {
            self.reported = Some((connected, topics));
            self.events.send(Event::Sockets { connected, topics });
        }
    }
}

async fn open(config: &Config) -> anyhow::Result<Socket> {
    let url = reqwest::Url::parse(&config.url)?;
    let host = url.host_str().unwrap_or_default();
    let port = url.port().unwrap_or(if url.scheme() == "wss" { 443 } else { 80 });
    let stream = if config.proxy.is_empty() {
        TcpStream::connect((host, port)).await?
    } else {
        connect_proxy(&config.proxy, host, port).await?
    };
    stream.set_nodelay(true)?;
    let connector = Connector::Rustls(Arc::new(rustls::ClientConfig::with_platform_verifier()?));
    let (socket, _) =
        client_async_tls_with_config(config.url.as_str(), stream, None, Some(connector)).await?;
    Ok(socket)
}

/// Asks a HTTP proxy to forward a connection.
async fn connect_proxy(proxy: &str, host: &str, port: u16) -> anyhow::Result<TcpStream> {
    let proxy = reqwest::Url::parse(proxy)?;
    let proxy_port = proxy.port_or_known_default().unwrap_or(8080);
    let mut stream = TcpStream::connect((proxy.host_str().unwrap_or_default(), proxy_port)).await?;
    let mut request = format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n");
    if !proxy.username().is_empty() {
        let decode = |text: &str| {
            percent_encoding::percent_decode_str(text).decode_utf8_lossy().into_owned()
        };
        let login = format!(
            "{}:{}",
            decode(proxy.username()),
            decode(proxy.password().unwrap_or_default())
        );
        request += &format!("Proxy-Authorization: Basic {}\r\n", BASE64_STANDARD.encode(login));
    }
    stream.write_all(format!("{request}\r\n").as_bytes()).await?;
    let mut answer = Vec::new();
    while !answer.ends_with(b"\r\n\r\n") {
        anyhow::ensure!(answer.len() < 8192, "invalid answer from the proxy");
        answer.push(stream.read_u8().await?);
    }
    let answer = String::from_utf8_lossy(&answer).into_owned();
    let accepted = answer.split(' ').nth(1).is_some_and(|status| status.starts_with('2'));
    anyhow::ensure!(accepted, "the proxy refused: {}", answer.lines().next().unwrap_or_default());
    Ok(stream)
}

/// Keeps a connection open until the task gets stopped.
async fn run(
    index: usize,
    config: Config,
    mut topics: watch::Receiver<Topics>,
    connected: watch::Sender<bool>,
    updates: mpsc::UnboundedSender<Update>,
) {
    let mut backoff = Backoff::new(Duration::from_secs(3 * 60));
    loop {
        match timeout(CONNECT_TIMEOUT, open(&config)).await {
            Ok(Ok(mut socket)) => {
                log::info!("Websocket {index} connected");
                let since = Instant::now();
                connected.send_replace(true);
                let reason = serve(&mut socket, &config.token, &mut topics, &updates).await;
                connected.send_replace(false);
                log::warn!("Websocket {index} disconnected: {reason:#}");
                // only start over with short delays if the connection was useful
                if since.elapsed() > Duration::from_secs(60) {
                    backoff = Backoff::new(Duration::from_secs(3 * 60));
                }
            }
            Ok(Err(error)) => log::warn!("Websocket {index} failed to connect: {error:#}"),
            Err(_) => log::warn!("Websocket {index} failed to connect in time"),
        }
        sleep(backoff.next()).await;
    }
}

async fn send_topics(
    socket: &mut Socket,
    kind: &str,
    token: &str,
    topics: &[&String],
) -> anyhow::Result<()> {
    for topics in topics.chunks(TOPICS_PER_MESSAGE) {
        let nonce = random_string(b"abcdefghijklmnopqrstuvwxyz0123456789", 30);
        let data = json!({"topics": topics, "auth_token": token});
        let message = json!({"type": kind, "nonce": nonce, "data": data});
        socket.send(Message::text(message.to_string())).await?;
    }
    Ok(())
}

/// Handles an open connection, and returns the reason for why it can't be used anymore.
async fn serve(
    socket: &mut Socket,
    token: &str,
    topics: &mut watch::Receiver<Topics>,
    updates: &mpsc::UnboundedSender<Update>,
) -> anyhow::Error {
    let mut submitted = Topics::new();
    let mut next_ping = Instant::now();
    let mut pong_deadline: Option<Instant> = None;
    topics.mark_changed();
    let result: anyhow::Result<()> = async {
        loop {
            tokio::select! {
                changed = topics.changed() => {
                    changed?;
                    let wanted = topics.borrow_and_update().clone();
                    let removed: Vec<&String> = submitted.difference(&wanted).collect();
                    send_topics(socket, "UNLISTEN", token, &removed).await?;
                    let added: Vec<&String> = wanted.difference(&submitted).collect();
                    send_topics(socket, "LISTEN", token, &added).await?;
                    submitted = wanted;
                }
                () = sleep_until(next_ping) => {
                    socket.send(Message::text(r#"{"type":"PING"}"#)).await?;
                    next_ping = Instant::now() + PING_INTERVAL;
                    pong_deadline = Some(Instant::now() + PONG_TIMEOUT);
                }
                () = sleep_until(pong_deadline.unwrap_or(next_ping)), if pong_deadline.is_some() => {
                    anyhow::bail!("no answer to a ping");
                }
                message = socket.next() => {
                    let Message::Text(text) = message.ok_or_else(|| anyhow::anyhow!("closed"))?? else {
                        continue;
                    };
                    let message: Value = serde_json::from_str(&text)?;
                    match message["type"].as_str().unwrap_or_default() {
                        "PONG" => pong_deadline = None,
                        "RECONNECT" => anyhow::bail!("reconnect requested"),
                        "MESSAGE" => {
                            let data = &message["data"];
                            let content = data["message"].as_str().unwrap_or_default();
                            if let (Some(topic), Ok(message)) =
                                (data["topic"].as_str(), serde_json::from_str(content))
                            {
                                updates.send(Update { topic: topic.to_owned(), message })?;
                            }
                        }
                        "RESPONSE" => {
                            if let Some(error) = message["error"].as_str().filter(|e| !e.is_empty()) {
                                log::error!("Topics were rejected: {error}");
                            }
                        }
                        kind => log::warn!("Unknown websocket message: {kind}"),
                    }
                }
            }
        }
    }
    .await;
    result.err().unwrap_or_else(|| anyhow::anyhow!("stopped"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topics(range: std::ops::Range<usize>) -> Topics {
        range.map(|i| format!("topic.{i:03}")).collect()
    }

    #[test]
    fn topics_fill_up_connections() {
        let sockets = assign(&[], &topics(0..120));
        assert_eq!(sockets.iter().map(BTreeSet::len).collect::<Vec<_>>(), [50, 50, 20]);
        assert_eq!(assign(&sockets, &topics(0..120)), sockets);
        assert!(assign(&sockets, &Topics::new()).is_empty());
    }

    #[test]
    fn unneeded_connections_are_closed_without_losing_topics() {
        let sockets = assign(&[], &topics(0..120));
        let wanted = topics(30..100);
        let fewer = assign(&sockets, &wanted);
        assert_eq!(fewer.len(), 2);
        assert_eq!(fewer.iter().flatten().cloned().collect::<Topics>(), wanted);
        assert!(fewer[1].is_superset(&topics(50..100)));
    }

    #[test]
    fn the_connection_limit_is_respected() {
        let sockets = assign(&[], &topics(0..999));
        assert_eq!(sockets.len(), MAX_SOCKETS);
        assert!(sockets.iter().all(|s| s.len() == TOPICS_PER_SOCKET));
    }
}
