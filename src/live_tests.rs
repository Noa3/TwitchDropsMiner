//! Checks whether the real Twitch still answers as expected. An account isn't needed.
//! cargo test -- --ignored --nocapture real_twitch

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::timeout;

use crate::api::{Api, Endpoints};
use crate::channel::{Channel, Watched, watch_streams};
use crate::events::Events;
use crate::gql;
use crate::pubsub::{Config, PubSub};
use crate::storage::{Session, Settings};

const GAMES: [&str; 5] = ["rust", "world-of-warcraft", "overwatch-2", "fortnite", "marvel-rivals"];

#[tokio::test]
#[ignore]
async fn real_twitch() {
    let (sender, _events) = mpsc::unbounded_channel();
    let events = Events(sender);
    let (settings, session) = (Settings::default(), Session::default());
    let api = Api::new(&settings, session, Endpoints::default(), events.clone()).unwrap();
    let api = Arc::new(api);
    api.ensure_device_id().await.expect("device ID");
    println!("received a device ID");

    let operations = GAMES.map(|slug| gql::game_directory(slug, 10));
    let mut channels: Vec<Channel> = Vec::new();
    for (slug, answer) in GAMES.iter().zip(api.gql_all(&operations).await.expect("directories")) {
        let answer = answer.expect("directory");
        let edges = answer["data"]["game"]["streams"]["edges"].as_array().cloned();
        let found = edges.unwrap_or_default();
        let found: Vec<_> =
            found.iter().filter_map(|edge| Channel::from_directory(&edge["node"])).collect();
        println!("{slug}: {} channels with drops", found.len());
        channels.extend(found);
    }
    channels.sort_by_key(|channel| std::cmp::Reverse(channel.viewers()));
    let channel = channels.first_mut().expect("no game has channels with drops right now");

    let answer = api.gql(gql::stream_info(&channel.login)).await.expect("stream information");
    channel.update(&answer, true);
    let stream = channel.stream.clone().expect("the channel is online");
    println!("stream information: {:?}, {} viewers", stream.game, stream.viewers);
    assert!(stream.game.is_some());

    let watched = Watched { login: channel.login.clone(), broadcast_id: stream.broadcast_id };
    let (_watched, receiver) = watch::channel(Some(watched));
    let (reports, mut received) = mpsc::unbounded_channel();
    let watching = tokio::spawn(watch_streams(api.clone(), receiver, reports));
    for _ in 0..2 {
        let report = timeout(Duration::from_secs(60), received.recv()).await.expect("no report");
        assert_eq!(report, Some(true), "the stream can't be watched");
        println!("watched the stream");
    }
    watching.abort();

    let (updates, mut received) = mpsc::unbounded_channel();
    let url = api.endpoints.pubsub.clone();
    let config = Config { url, token: String::new(), proxy: String::new() };
    let mut pubsub = PubSub::new(config, updates, events);
    pubsub.set_topics(&[format!("video-playback-by-id.{}", channel.id)].into());
    let update = timeout(Duration::from_secs(90), received.recv()).await.expect("no update");
    println!("live update: {:?}", update.expect("connected"));
}

#[tokio::test]
#[ignore]
async fn real_releases() {
    crate::util::init_tls();
    let newest = crate::updates::newest_release(reqwest::Client::new()).await.expect("releases");
    println!("newest release: {newest:?}");
}
