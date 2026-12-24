//! Channels, and pretending to watch them.

use std::sync::Arc;
use std::time::Duration;

use reqwest::Method;
use reqwest::header::{CONNECTION, HeaderMap, HeaderValue};
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::time::{Instant, sleep_until};

use crate::api::{Api, ApiError, ApiResult};
use crate::events::ChannelRow;
use crate::gql;
use crate::model::{AclChannel, Game, Target, parse_id};

/// How often Twitch has to be told that a stream is being watched.
const WATCH_INTERVAL: Duration = Duration::from_secs(20);

#[derive(Debug, Clone)]
pub struct Stream {
    pub broadcast_id: u64,
    pub game: Option<Game>,
    pub viewers: u64,
    pub drops_enabled: bool,
}

#[derive(Debug, Clone)]
pub struct Channel {
    pub id: u64,
    pub login: String,
    pub display_name: Option<String>,
    /// The channel is on the list of allowed channels of a campaign. These are preferred.
    pub acl_based: bool,
    pub stream: Option<Stream>,
    /// When to ask Twitch for the current state of the stream.
    pub check_at: Option<Instant>,
    /// Watching the channel didn't result in any progress, so use it as the last resort.
    pub avoid_until: Option<Instant>,
}

impl Channel {
    pub fn from_acl(channel: &AclChannel) -> Self {
        Self {
            id: channel.id,
            login: channel.login.clone(),
            display_name: channel.display_name.clone(),
            acl_based: true,
            stream: None,
            check_at: None,
            avoid_until: None,
        }
    }

    /// Reads an entry of a game's directory.
    pub fn from_directory(data: &Value) -> Option<Self> {
        let broadcaster = &data["broadcaster"];
        Some(Self {
            id: parse_id(&broadcaster["id"])?,
            login: broadcaster["login"].as_str()?.to_owned(),
            display_name: broadcaster["displayName"].as_str().map(str::to_owned),
            acl_based: false,
            stream: Some(Stream {
                broadcast_id: parse_id(&data["id"])?,
                game: Game::from_json(&data["game"]),
                viewers: data["viewersCount"].as_u64().unwrap_or(0),
                drops_enabled: true,
            }),
            check_at: None,
            avoid_until: None,
        })
    }

    /// Applies the answer to a `gql::stream_info` request.
    pub fn update(&mut self, answer: &Value, drops_enabled: bool) {
        let user = &answer["data"]["user"];
        if self.display_name.is_none() {
            self.display_name = user["displayName"].as_str().map(str::to_owned);
        }
        let stream = &user["stream"];
        self.stream = parse_id(&stream["id"]).map(|broadcast_id| Stream {
            broadcast_id,
            game: Game::from_json(&user["broadcastSettings"]["game"]),
            viewers: stream["viewersCount"].as_u64().unwrap_or(0),
            drops_enabled,
        });
    }

    pub fn name(&self) -> &str {
        self.display_name.as_deref().unwrap_or(&self.login)
    }

    pub fn game(&self) -> Option<&Game> {
        self.stream.as_ref()?.game.as_ref()
    }

    pub fn viewers(&self) -> Option<u64> {
        Some(self.stream.as_ref()?.viewers)
    }

    pub fn target(&self) -> Target<'_> {
        Target { channel_id: self.id, game: self.game(), ignore_game: false }
    }

    pub fn row(&self) -> ChannelRow {
        ChannelRow {
            id: self.id,
            name: self.name().to_owned(),
            login: self.login.clone(),
            game: self.game().cloned(),
            viewers: self.viewers(),
            online: self.stream.is_some(),
            pending: self.stream.is_none() && self.check_at.is_some(),
            drops_enabled: self.stream.as_ref().is_some_and(|s| s.drops_enabled),
            acl_based: self.acl_based,
        }
    }
}

/// The stream that is being watched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Watched {
    pub login: String,
    pub broadcast_id: u64,
}

/// Watches the given stream until the task gets stopped. Reports every attempt.
pub async fn watch_streams(
    api: Arc<Api>,
    mut watched: watch::Receiver<Option<Watched>>,
    reports: mpsc::UnboundedSender<bool>,
) {
    let mut playlist: Option<(Watched, String)> = None;
    loop {
        let Some(stream) = watched.borrow_and_update().clone() else {
            if watched.changed().await.is_err() {
                return;
            }
            continue;
        };
        let started = Instant::now();
        if playlist.as_ref().is_none_or(|(current, _)| *current != stream) {
            playlist = match playlist_url(&api, &stream.login).await {
                Ok(url) => Some((stream.clone(), url)),
                Err(error) => {
                    log::warn!("No playlist for {}: {error}", stream.login);
                    None
                }
            };
        }
        let success = match &playlist {
            Some((_, url)) => fetch_segments(&api, url).await.unwrap_or_else(|error| {
                log::warn!("Watching {} failed: {error}", stream.login);
                false
            }),
            None => false,
        };
        if !success {
            // the address may have expired
            playlist = None;
        }
        if reports.send(success).is_err() {
            return;
        }
        tokio::select! {
            () = sleep_until(started + WATCH_INTERVAL) => {}
            changed = watched.changed() => if changed.is_err() { return },
        }
    }
}

async fn playlist_url(api: &Api, login: &str) -> ApiResult<String> {
    let answer = api.gql(gql::playback_token(login)).await?;
    let token = &answer["data"]["streamPlaybackAccessToken"];
    let (Some(value), Some(signature)) = (token["value"].as_str(), token["signature"].as_str())
    else {
        return Err(ApiError::Unexpected("no playback token received".into()));
    };
    let url = format!("{}/{login}.m3u8", api.endpoints.playlists);
    let url = reqwest::Url::parse_with_params(&url, [("sig", signature), ("token", value)])
        .map_err(|error| ApiError::Unexpected(error.to_string()))?;
    let playlist = api.get(url.as_str()).await?.text();
    // the last entry usually has the lowest quality
    let last = playlist.lines().rev().map(str::trim).find(|line| line.starts_with("http"));
    last.map(str::to_owned).ok_or_else(|| {
        ApiError::Unexpected(format!(
            "invalid playlist {:?}",
            playlist.chars().take(200).collect::<String>()
        ))
    })
}

/// Asking for the headers of the video segments is enough to earn drops,
/// so there's no need to download any video.
async fn fetch_segments(api: &Api, playlist_url: &str) -> ApiResult<bool> {
    // Twitch closes these connections shortly after answering
    let headers = HeaderMap::from_iter([(CONNECTION, HeaderValue::from_static("close"))]);
    let playlist = api.request(Method::GET, playlist_url, headers, None).await?;
    if !playlist.status.is_success() {
        return Ok(false);
    }
    let playlist = playlist.text();
    let mut found = false;
    for line in playlist.lines().map(str::trim) {
        if line.starts_with("http") {
            found = true;
            let reply = api.request(Method::HEAD, line, HeaderMap::new(), None).await?;
            if !reply.status.is_success() {
                return Ok(false);
            }
        }
    }
    Ok(found)
}
