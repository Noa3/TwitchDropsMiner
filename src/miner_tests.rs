//! Runs the whole miner against an imitation of Twitch.

use std::collections::{BTreeSet, HashSet};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{any, get, post};
use axum::{Json, Router};
use chrono::Utc;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc};
use tokio::time::timeout;

use crate::api::{CLIENT_ID, Endpoints};
use crate::events::{Command, Event, Events, Login};
use crate::miner::{Setup, run};
use crate::model::Campaign;
use crate::storage::{self, Session, Settings};

const USER: u64 = 7;

struct Twitch {
    address: String,
    token: Mutex<String>,
    online: Mutex<HashSet<u64>>,
    claimed: Mutex<HashSet<String>>,
    /// IDs of campaigns that are only needed to fill the inventory.
    more_campaigns: Mutex<Vec<String>>,
    /// Everything that was requested.
    log: Mutex<Vec<String>>,
    topics: Mutex<BTreeSet<String>>,
    push: broadcast::Sender<String>,
}

fn message(topic: &str, content: Value) -> String {
    let data = json!({"topic": topic, "message": content.to_string()});
    json!({"type": "MESSAGE", "data": data}).to_string()
}

impl Twitch {
    async fn start() -> Arc<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let twitch = Arc::new(Self {
            address: listener.local_addr().unwrap().to_string(),
            token: Mutex::new("token1".into()),
            online: Mutex::new(HashSet::from([11, 12, 21])),
            claimed: Mutex::default(),
            more_campaigns: Mutex::default(),
            log: Mutex::default(),
            topics: Mutex::default(),
            push: broadcast::channel(16).0,
        });
        let app = Router::new()
            .route("/", get(|| async { [("Set-Cookie", "unique_id=device; Path=/")] }))
            .route("/oauth2/validate", get(validate))
            .route("/oauth2/revoke", post(revoke))
            .route("/gql", post(gql))
            .route("/hls/{file}", get(playlist))
            .route("/segments", get(segments))
            .route("/segment", any(segment))
            .route("/pubsub", get(pubsub))
            .with_state(twitch.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        twitch
    }

    fn endpoints(&self) -> Endpoints {
        Endpoints::test_server(&self.address)
    }

    fn note(&self, entry: impl Into<String>) {
        self.log.lock().unwrap().push(entry.into());
    }

    fn count(&self, entry: &str) -> usize {
        self.log.lock().unwrap().iter().filter(|e| *e == entry).count()
    }

    fn send(&self, topic: &str, content: Value) {
        self.push.send(message(topic, content)).unwrap();
    }

    fn is_authorized(&self, headers: &axum::http::HeaderMap) -> bool {
        let expected = format!("OAuth {}", self.token.lock().unwrap());
        headers.get("Authorization").is_some_and(|value| *value == *expected)
    }

    fn game(id: u64, name: &str) -> Value {
        json!({"id": id.to_string(), "displayName": name, "slug": name.to_lowercase(),
               "boxArtURL": "https://cdn/art/1-285x380.jpg"})
    }

    fn stream(&self, channel: u64) -> Value {
        let (game, viewers) = match channel {
            11 => (Self::game(100, "Alpha"), 500),
            12 => (Self::game(100, "Alpha"), 100),
            _ => (Self::game(200, "Beta"), 5),
        };
        let stream = self
            .online
            .lock()
            .unwrap()
            .contains(&channel)
            .then(|| json!({"id": (channel * 10).to_string(), "viewersCount": viewers}));
        json!({"id": channel.to_string(), "displayName": format!("Channel{channel}"),
               "stream": stream, "broadcastSettings": {"game": game, "title": ""}})
    }

    fn campaign(&self, id: &str) -> Value {
        let now = Utc::now();
        let start = (now - chrono::Duration::hours(5)).to_rfc3339();
        let end = (now + chrono::Duration::hours(20)).to_rfc3339();
        let drop = |drop: &str, minutes: i64, watched: i64, before: Option<&str>| {
            let claimed = self.claimed.lock().unwrap().contains(drop);
            json!({
                "id": drop, "name": drop, "requiredMinutesWatched": minutes,
                "startAt": start, "endAt": end,
                "preconditionDrops": before.map(|id| vec![json!({"id": id})]),
                "benefitEdges": [{"benefit": {
                    "id": format!("benefit-{drop}"), "name": format!("Reward {drop}"),
                    "distributionType": "DIRECT_ENTITLEMENT", "imageAssetURL": "",
                }}],
                "self": {"dropInstanceID": null, "isClaimed": claimed,
                         "currentMinutesWatched": watched},
            })
        };
        let (game, linked, channels, drops) = match id {
            "alpha" => (
                Self::game(100, "Alpha"),
                true,
                Value::Null,
                vec![drop("a1", 30, 10, None), drop("a2", 60, 0, Some("a1"))],
            ),
            "beta" => (
                Self::game(200, "Beta"),
                true,
                json!([{"id": "21", "name": "channel21", "displayName": "Channel21"}]),
                vec![drop("b1", 45, 0, None)],
            ),
            "gamma" => {
                (Self::game(300, "Gamma"), false, Value::Null, vec![drop("c1", 30, 0, None)])
            }
            // like "finished-12"
            id => {
                let (kind, number) = id.split_once('-').unwrap();
                let game = Self::game(1000 + number.parse::<u64>().unwrap(), &format!("Game {id}"));
                let mut reward = drop(id, 30, 0, None);
                reward["self"]["isClaimed"] = (kind == "finished").into();
                (game, kind != "unlinked", Value::Null, vec![reward])
            }
        };
        json!({
            "id": id, "name": format!("Campaign {id}"), "status": "ACTIVE", "game": game,
            "self": {"isAccountConnected": linked}, "accountLinkURL": "https://link",
            "startAt": start, "endAt": end, "timeBasedDrops": drops,
            "allow": {"channels": channels, "isEnabled": true},
        })
    }

    fn answer(&self, operation: &Value) -> Value {
        let name = operation["operationName"].as_str().unwrap();
        let variables = &operation["variables"];
        self.note(name);
        let data = match name {
            "Inventory" => json!({"currentUser": {"inventory": {
                "dropCampaignsInProgress": null, "gameEventDrops": []}}}),
            "ViewerDropsDashboard" => {
                let more = self.more_campaigns.lock().unwrap().clone();
                let campaigns: Vec<Value> = ["alpha", "beta", "gamma", "broken"]
                    .map(str::to_owned)
                    .into_iter()
                    .chain(more)
                    .map(|id| json!({"id": id, "status": "ACTIVE"}))
                    .chain([json!({"id": "old", "status": "EXPIRED"})])
                    .collect();
                json!({"currentUser": {"dropCampaigns": campaigns}})
            }
            "DropCampaignDetails" => match variables["dropID"].as_str().unwrap() {
                "broken" => return json!({"errors": [{"message": "campaign not found"}]}),
                // has to be repeated without repeating all others
                "beta" if self.count("retried") == 0 => {
                    self.note("retried");
                    return json!({"errors": [{"message": "service timeout"}]});
                }
                id => json!({"user": {"dropCampaign": self.campaign(id)}}),
            },
            "VideoPlayerStreamInfoOverlayChannel" => {
                let login = variables["channel"].as_str().unwrap();
                json!({"user": self.stream(login.trim_start_matches("channel").parse().unwrap())})
            }
            "DirectoryPage_Game" => {
                if variables["slug"] == "gamma" {
                    let gamma = json!({"node": {
                        "id": "310", "game": Self::game(300, "Gamma"), "viewersCount": 9,
                        "broadcaster": {"id": "31", "login": "channel31", "displayName": "Channel31"},
                    }});
                    return json!({"data": {"game": {"streams": {"edges": [gamma]}}}});
                }
                if variables["slug"].as_str().unwrap().starts_with("game ") {
                    return json!({"data": {"game": {"streams": {"edges": []}}}});
                }
                assert_eq!(variables["slug"], "alpha");
                let online = self.online.lock().unwrap().clone();
                let streams: Vec<Value> = [12, 11]
                    .into_iter()
                    .filter(|id| online.contains(id))
                    .map(|id| {
                        let stream = self.stream(id);
                        json!({"node": {
                            "id": stream["stream"]["id"], "game": Self::game(100, "Alpha"),
                            "viewersCount": stream["stream"]["viewersCount"],
                            "broadcaster": {"id": id.to_string(), "login": format!("channel{id}"),
                                            "displayName": format!("Channel{id}")},
                        }})
                    })
                    // deleted accounts don't have a broadcaster
                    .chain([json!({"node": {"id": "1", "broadcaster": null}})])
                    .collect();
                json!({"game": {"streams": {"edges": streams}}})
            }
            "PlaybackAccessToken" => {
                json!({"streamPlaybackAccessToken": {"value": "{\"a\": 1}", "signature": "s"}})
            }
            "DropsPage_ClaimDropRewards" => {
                let id = variables["input"]["dropInstanceID"].as_str().unwrap();
                if id == "claim-c1" {
                    // looks like a success, but the drop stays unclaimed
                    return json!({"data": {"claimDropRewards": {
                        "status": "ELIGIBLE_FOR_ALL", "isUserAccountConnected": false}}});
                }
                self.claimed.lock().unwrap().insert(id.trim_start_matches("claim-").to_owned());
                json!({"claimDropRewards": {
                    "status": "ELIGIBLE_FOR_ALL", "isUserAccountConnected": true}})
            }
            "DropCurrentSessionContext" => json!({"currentUser": {"dropCurrentSession": null}}),
            name => panic!("unexpected operation: {name}"),
        };
        json!({"data": data})
    }
}

type Shared = State<Arc<Twitch>>;

async fn validate(State(twitch): Shared, headers: axum::http::HeaderMap) -> Response {
    if !twitch.is_authorized(&headers) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    Json(json!({"client_id": CLIENT_ID, "user_id": USER.to_string()})).into_response()
}

async fn revoke(State(twitch): Shared) {
    twitch.note("revoke");
    *twitch.token.lock().unwrap() = "token2".into();
}

async fn gql(
    State(twitch): Shared,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if !twitch.is_authorized(&headers) {
        return (StatusCode::UNAUTHORIZED, Json(json!({"error": "Unauthorized"}))).into_response();
    }
    Json(match body {
        Value::Array(operations) => operations.iter().map(|op| twitch.answer(op)).collect(),
        operation => twitch.answer(&operation),
    })
    .into_response()
}

async fn playlist(State(twitch): Shared) -> String {
    format!("#EXTM3U\nhttp://{0}/best\n#EXT\nhttp://{0}/segments\n", twitch.address)
}

async fn segments(State(twitch): Shared) -> String {
    format!("#EXTM3U\nhttp://{0}/segment\n#EXT\nhttp://{0}/segment\n", twitch.address)
}

async fn segment(State(twitch): Shared, method: axum::http::Method) {
    assert_eq!(method, axum::http::Method::HEAD, "video must not be downloaded");
    twitch.note("watched");
}

async fn pubsub(State(twitch): Shared, upgrade: WebSocketUpgrade) -> Response {
    upgrade.on_upgrade(move |socket| serve_pubsub(twitch, socket))
}

async fn serve_pubsub(twitch: Arc<Twitch>, mut socket: WebSocket) {
    let mut push = twitch.push.subscribe();
    loop {
        tokio::select! {
            Ok(message) = push.recv() => {
                if socket.send(Message::Text(message.into())).await.is_err() {
                    return;
                }
            }
            message = socket.recv() => {
                let Some(Ok(Message::Text(text))) = message else { return };
                let message: Value = serde_json::from_str(&text).unwrap();
                let list = message["data"]["topics"].as_array().cloned().unwrap_or_default();
                let list = list.iter().map(|topic| topic.as_str().unwrap().to_owned());
                let answer = match message["type"].as_str().unwrap() {
                    "PING" => json!({"type": "PONG"}),
                    kind => {
                        let mut topics = twitch.topics.lock().unwrap();
                        match kind {
                            "LISTEN" => topics.extend(list),
                            _ => list.for_each(|topic| {
                            topics.remove(&topic);
                        }),
                        }
                        json!({"type": "RESPONSE", "error": ""})
                    }
                };
                if socket.send(Message::Text(answer.to_string().into())).await.is_err() {
                    return;
                }
            }
        }
    }
}

struct Ui {
    events: mpsc::UnboundedReceiver<Event>,
    commands: mpsc::UnboundedSender<Command>,
}

impl Ui {
    async fn wait<T>(&mut self, what: &str, mut check: impl FnMut(&Event) -> Option<T>) -> T {
        let mut seen = Vec::new();
        let search = async {
            loop {
                let event = self.events.recv().await.expect("the miner stopped");
                if let Some(result) = check(&event) {
                    return result;
                }
                if !matches!(event, Event::Sockets { .. } | Event::Inventory(_)) {
                    seen.push(event);
                }
            }
        };
        match timeout(Duration::from_secs(20), search).await {
            Ok(result) => result,
            Err(_) => panic!("timed out waiting for {what}, got: {seen:#?}"),
        }
    }

    async fn watching(&mut self, id: u64) {
        let check =
            |event: &Event| matches!(event, Event::Watching(Some(i)) if *i == id).then_some(());
        self.wait(&format!("channel {id}"), check).await;
    }

    async fn login(&mut self, state: Login) {
        let check = |event: &Event| matches!(event, Event::Login(s) if *s == state).then_some(());
        self.wait(&format!("{state:?}"), check).await;
    }

    async fn campaign(&mut self, id: &str) -> Campaign {
        self.wait("a campaign update", |event| match event {
            Event::Campaign(campaign) if campaign.id == id => Some((**campaign).clone()),
            _ => None,
        })
        .await
    }
}

fn start(twitch: &Twitch, dir: &std::path::Path, settings: Settings) -> Ui {
    let (events_sender, events) = mpsc::unbounded_channel();
    let (commands, commands_receiver) = mpsc::unbounded_channel();
    tokio::spawn(run(Setup {
        dir: dir.to_owned(),
        settings,
        endpoints: twitch.endpoints(),
        events: Events(events_sender),
        commands: commands_receiver,
    }));
    Ui { events, commands }
}

#[tokio::test(flavor = "multi_thread")]
async fn mines_drops_from_start_to_finish() {
    let twitch = Twitch::start().await;
    let dir = tempfile::tempdir().unwrap();
    let session = Session { access_token: Some("token1".into()), device_id: None };
    session.save(dir.path()).unwrap();
    let settings =
        Settings { priority: vec!["Alpha".into(), "Beta".into()], ..Settings::default() };
    let mut ui = start(&twitch, dir.path(), settings.clone());

    ui.login(Login::LoggedIn(USER)).await;
    assert_eq!(Session::load(dir.path()).device_id.as_deref(), Some("device"));
    let names = ui
        .wait("the inventory", |event| match event {
            Event::Inventory(list) => Some(list.iter().map(|c| c.id.clone()).collect::<Vec<_>>()),
            _ => None,
        })
        .await;
    // linked campaigns come first, and incomplete ones don't break the others
    assert_eq!((names.len(), names[2].as_str()), (3, "gamma"));
    assert_eq!(twitch.count("DropCampaignDetails"), 5, "only the failed request is repeated");

    // the most important game, and its biggest channel
    ui.watching(11).await;
    let progress = |event: &Event| match event {
        Event::Progress(Some((campaign, drop))) => Some((campaign.clone(), drop.clone())),
        _ => None,
    };
    assert_eq!(ui.wait("progress", progress).await, ("alpha".into(), "a1".into()));
    let ready = async {
        while twitch.count("watched") < 2 || twitch.topics.lock().unwrap().len() != 8 {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    };
    timeout(Duration::from_secs(10), ready).await.expect("nothing was watched");

    let drops = format!("user-drop-events.{USER}");
    let data = json!({"drop_id": "a1", "current_progress_min": 12, "required_progress_min": 30});
    twitch.send(&drops, json!({"type": "drop-progress", "data": data}));
    assert_eq!(ui.campaign("alpha").await.drop("a1").unwrap().current_minutes(), 12);

    // the next best channel is used when the current one goes offline
    twitch.online.lock().unwrap().remove(&11);
    twitch.send("video-playback-by-id.11", json!({"type": "stream-down"}));
    ui.watching(12).await;
    // ... and it's not left again just because the other one comes back
    twitch.online.lock().unwrap().insert(11);
    twitch.send("video-playback-by-id.11", json!({"type": "stream-up"}));
    let back =
        |event: &Event| matches!(event, Event::Channel(c) if c.id == 11 && c.online).then_some(());
    ui.wait("channel 11 to come back", back).await;

    let data = json!({"drop_id": "a1", "drop_instance_id": "claim-a1"});
    twitch.send(&drops, json!({"type": "drop-claim", "data": data}));
    let reward = |event: &Event| match event {
        Event::Claimed { game, reward } => Some(format!("{game}: {reward}")),
        _ => None,
    };
    assert_eq!(ui.wait("the reward", reward).await, "Alpha: Reward a1 (1/2)");
    assert_eq!(ui.wait("the next drop", progress).await, ("alpha".into(), "a2".into()));

    // changed priorities are used right away
    let settings = Settings { priority: vec!["Beta".into()], ..settings };
    ui.commands.send(Command::Settings(Box::new(settings.clone()))).unwrap();
    ui.watching(21).await;
    assert_eq!(Settings::load(dir.path()), settings);

    ui.commands.send(Command::Logout).unwrap();
    ui.login(Login::Required).await;
    assert_eq!(twitch.count("revoke"), 1);
    assert_eq!(Session::load(dir.path()).access_token, None);
    let address = "https://www.twitch.tv/#access_token=token2&scope=";
    ui.commands.send(Command::LoginAddress(address.into())).unwrap();
    ui.login(Login::LoggedIn(USER)).await;
    ui.watching(21).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn asks_for_a_new_login_when_the_old_one_expires() {
    let twitch = Twitch::start().await;
    let dir = tempfile::tempdir().unwrap();
    let session = Session { access_token: Some("token1".into()), device_id: Some("d".into()) };
    session.save(dir.path()).unwrap();
    let settings = Settings { priority: vec!["Beta".into()], ..Settings::default() };
    let mut ui = start(&twitch, dir.path(), settings);
    ui.watching(21).await;
    *twitch.token.lock().unwrap() = "token2".into();
    ui.commands.send(Command::Reload).unwrap();
    ui.login(Login::Required).await;
    // the device stays the same
    assert_eq!(Session::load(dir.path()).device_id.as_deref(), Some("d"));
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_when_there_is_nothing_to_mine() {
    let twitch = Twitch::start().await;
    let dir = tempfile::tempdir().unwrap();
    let session = Session { access_token: Some("token1".into()), device_id: Some("d".into()) };
    session.save(dir.path()).unwrap();
    let mut ui = start(&twitch, dir.path(), Settings::default());
    let idle =
        |event: &Event| matches!(event, Event::Mood(crate::events::Mood::Idle)).then_some(());
    ui.wait("the idle state", idle).await;
    assert_eq!(twitch.count("watched"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn unlinked_games_are_mined_on_request() {
    let twitch = Twitch::start().await;
    let dir = tempfile::tempdir().unwrap();
    let session = Session { access_token: Some("token1".into()), device_id: Some("d".into()) };
    session.save(dir.path()).unwrap();
    let settings =
        Settings { priority: vec!["Gamma".into(), "Beta".into()], ..Settings::default() };
    let mut ui = start(&twitch, dir.path(), settings.clone());
    ui.watching(21).await;
    let settings = Settings { mine_unlinked: true, ..settings };
    ui.commands.send(Command::Settings(Box::new(settings))).unwrap();
    ui.watching(31).await;

    // if it turns out that the link is necessary, the time is used for something else
    let data = json!({"drop_id": "c1", "drop_instance_id": "claim-c1"});
    let message = json!({"type": "drop-claim", "data": data});
    twitch.send(&format!("user-drop-events.{USER}"), message);
    let mut messages = Vec::new();
    let switched = |event: &Event| {
        match event {
            Event::Claimed { reward, .. } => panic!("{reward} wasn't claimed"),
            Event::Log(message) => messages.push(message.clone()),
            _ => {}
        }
        matches!(event, Event::Watching(Some(21))).then_some(())
    };
    ui.wait("the next game", switched).await;
    let about_link = messages.iter().filter(|m| m.contains("Gamma") && m.contains("Reward c1"));
    assert_eq!(about_link.count(), 1, "{messages:?}");
    assert!(!messages.iter().any(|m| m.contains("Claimed drop")), "{messages:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn new_campaigns_are_announced_once() {
    let twitch = Twitch::start().await;
    let dir = tempfile::tempdir().unwrap();
    let session = Session { access_token: Some("token1".into()), device_id: Some("d".into()) };
    session.save(dir.path()).unwrap();
    storage::save_known_campaigns(dir.path(), &["alpha".to_owned()].into()).unwrap();
    let settings = Settings { priority: vec!["Beta".into()], ..Settings::default() };
    let mut ui = start(&twitch, dir.path(), settings);
    let announced = |event: &Event| match event {
        Event::NewCampaigns(names) => Some(names.clone()),
        _ => None,
    };
    // Gamma is new as well, but not on the priority list
    assert_eq!(ui.wait("the announcement", announced).await, ["Beta: Campaign beta"]);
    ui.watching(21).await;
    ui.commands.send(Command::Reload).unwrap();
    let mut again = false;
    let reloaded = |event: &Event| {
        again |= matches!(event, Event::NewCampaigns(_));
        matches!(event, Event::Watching(Some(21))).then_some(())
    };
    ui.wait("the reload", reloaded).await;
    assert!(!again);
}

/// Lets a development build run without the real Twitch. The address is written into a file:
/// TDM_SERVER_FILE=file cargo test -- --ignored imitation
/// TDM_TEST_SERVER=address cargo run -- --data-dir folder
#[tokio::test(flavor = "multi_thread")]
#[ignore]
async fn imitation_of_twitch() {
    let file = std::env::var("TDM_SERVER_FILE").expect("file is required");
    let twitch = Twitch::start().await;
    let groups = [("linked", 40), ("finished", 25), ("unlinked", 100)];
    *twitch.more_campaigns.lock().unwrap() = groups
        .into_iter()
        .flat_map(|(kind, amount)| (0..amount).map(move |number| format!("{kind}-{number}")))
        .collect();
    std::fs::write(file, &twitch.address).unwrap();
    let topic = format!("user-drop-events.{USER}");
    while !twitch.topics.lock().unwrap().contains(&topic) {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    for minutes in 11..=30 {
        tokio::time::sleep(Duration::from_secs(2)).await;
        let data = json!({"drop_id": "a1", "current_progress_min": minutes});
        let _ = twitch.push.send(message(&topic, json!({"type": "drop-progress", "data": data})));
    }
    let data = json!({"drop_id": "a1", "drop_instance_id": "claim-a1"});
    let _ = twitch.push.send(message(&topic, json!({"type": "drop-claim", "data": data})));
    tokio::time::sleep(Duration::from_secs(60)).await;
}
