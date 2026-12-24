//! Ties everything together: finds campaigns, picks channels, tracks the progress, claims drops.
//!
//! The miner owns its whole state and handles one thing at a time. Only watching the stream and
//! receiving live updates happen in the background, both of which report back through channels.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use chrono::Utc;
use serde_json::Value;
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;
use tokio::time::{Instant, MissedTickBehavior, interval, sleep};

use crate::api::{Api, ApiError, ApiResult, Endpoints};
use crate::browser::{self, Browser};
use crate::channel::{Channel, Watched, watch_streams};
use crate::events::{Command, Event, Events, Login, Mood};
use crate::gql;
use crate::i18n::{t, tf};
use crate::model::{Campaign, Game, Target, Time, merge_json, parse_time};
use crate::planner::{Rules, wanted_games};
use crate::pubsub::{Config, MAX_SOCKETS, PubSub, TOPICS_PER_SOCKET, Update};
use crate::storage::{self, Session, Settings};
use crate::util::Backoff;

/// Every channel needs two topics, another two are needed for the user.
const MAX_CHANNELS: usize = (MAX_SOCKETS * TOPICS_PER_SOCKET - 2) / 2;
const CHANNELS_PER_GAME: u32 = 20;
/// A notification has room for a couple of lines.
const NEW_CAMPAIGNS_SHOWN: usize = 4;
const RELOAD_INTERVAL: chrono::Duration = chrono::Duration::hours(1);
/// Twitch announces streams before their data becomes available.
const ONLINE_DELAY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 120 });
/// Changed settings are applied after this long without another change.
const SETTINGS_DELAY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 3 });
/// If Twitch didn't report any progress for this long, ask for it.
const PROGRESS_TIMEOUT: Duration = Duration::from_secs(50);
/// How long to wait for a report after watching.
const PROGRESS_DELAY: Duration = Duration::from_secs(15);
/// Without any new minutes for this long, the channel most likely can't be used to earn the drop.
const STALL_TIMEOUT: Duration = Duration::from_secs(10 * 60);
const AVOID_TIME: Duration = Duration::from_secs(60 * 60);
/// The next drop can be earned a couple of seconds after claiming the previous one.
const CLAIM_DELAY: Duration = Duration::from_secs(if cfg!(test) { 0 } else { 4 });

/// Why a session ended without an error.
enum End {
    /// Start again, using the current settings and login.
    Restart,
    /// The user interface is gone.
    Exit,
}

pub struct Setup {
    pub dir: PathBuf,
    pub settings: Settings,
    pub endpoints: Endpoints,
    pub events: Events,
    pub commands: mpsc::UnboundedReceiver<Command>,
}

/// Runs until the user interface is closed. Errors lead to another attempt after a while.
pub async fn run(mut setup: Setup) {
    let mut backoff = Backoff::new(Duration::from_secs(15 * 60));
    loop {
        let started = Instant::now();
        let error = match session(&mut setup).await {
            Ok(End::Exit) => return,
            Ok(End::Restart) => continue,
            Err(ApiError::Unauthorized) => {
                log::info!("The login is not valid anymore");
                let session = Session { access_token: None, ..Session::load(&setup.dir) };
                save(session.save(&setup.dir));
                continue;
            }
            Err(error) => error,
        };
        if started.elapsed() > Duration::from_secs(60 * 60) {
            backoff = Backoff::new(Duration::from_secs(15 * 60));
        }
        setup.events.send(Event::Mood(Mood::Error));
        setup.events.status(t("gui/status/error"));
        setup.events.log(error.to_string());
        let retry = sleep(backoff.next() + Duration::from_secs(30));
        tokio::pin!(retry);
        loop {
            tokio::select! {
                () = &mut retry => break,
                command = setup.commands.recv() => match command {
                    None => return,
                    Some(Command::Settings(settings)) => {
                        setup.settings = *settings;
                        save(setup.settings.save(&setup.dir));
                    }
                    Some(Command::Reload) => break,
                    Some(_) => {}
                }
            }
        }
    }
}

fn save(result: std::io::Result<()>) {
    if let Err(error) = result {
        log::error!("Failed to save: {error}");
    }
}

/// Everything between logging in and logging out.
async fn session(setup: &mut Setup) -> ApiResult<End> {
    let events = setup.events.clone();
    events.send(Event::Mood(Mood::Starting));
    events.status(t("gui/login/logging_in"));
    let session = Session::load(&setup.dir);
    let api =
        Arc::new(Api::new(&setup.settings, session, setup.endpoints.clone(), events.clone())?);
    api.ensure_device_id().await?;
    let user_id = loop {
        match api.validate().await {
            Ok(user_id) => break user_id,
            Err(ApiError::Unauthorized) => {}
            Err(error) => return Err(error),
        }
        api.set_token(None);
        let Some(token) = login(setup, &events).await else {
            return Ok(End::Exit);
        };
        api.set_token(Some(token));
    };
    save(api.session().save(&setup.dir));
    events.send(Event::Login(Login::LoggedIn(user_id)));

    let (updates_sender, updates) = mpsc::unbounded_channel();
    let config = Config {
        url: setup.endpoints.pubsub.clone(),
        token: api.session().access_token.unwrap_or_default(),
        proxy: setup.settings.proxy.clone(),
    };
    let (watched, watched_receiver) = watch::channel(None);
    let (reports_sender, reports) = mpsc::unbounded_channel();
    let mut miner = Miner {
        pubsub: PubSub::new(config, updates_sender, events.clone()),
        watch_task: tokio::spawn(watch_streams(api.clone(), watched_receiver, reports_sender)),
        watched,
        api,
        events,
        user_id,
        campaigns: Vec::new(),
        unclaimable: HashSet::new(),
        waiting_for_link: HashSet::new(),
        wanted: Vec::new(),
        channels: Vec::new(),
        watching: None,
        pinned: None,
        triggers: BTreeSet::new(),
        reload_at: Utc::now(),
        replan_at: None,
        progress_check_at: None,
        progress_at: None,
        advanced_at: Instant::now(),
    };
    let end = miner.run(setup, updates, reports).await;
    miner.events.send(Event::Watching(None));
    miner.events.send(Event::Progress(None));
    miner.events.send(Event::Channels(Vec::new()));
    end
}

/// Waits for the user to log in. Returns nothing if the user interface is gone.
async fn login(setup: &mut Setup, events: &Events) -> Option<String> {
    events.send(Event::Mood(Mood::Idle));
    events.status(t("gui/login/required"));
    events.send(Event::Login(Login::Required));
    events.log(t("gui/login/request"));
    let mut open_browser = false;
    loop {
        let mut window = None;
        if std::mem::take(&mut open_browser) {
            events.log(t("login/browser/startup"));
            window = match browser::find_browser() {
                Some(path) => match Browser::open(&path, &browser::login_url(), &[]).await {
                    Ok(browser) => Some(browser),
                    Err(error) => {
                        log::error!("Failed to start {}: {error}", path.display());
                        None
                    }
                },
                None => None,
            };
            if window.is_some() {
                events.send(Event::Login(Login::InBrowser));
            } else {
                events.log(t("login/browser/not_found"));
                login_elsewhere(events);
            }
        }
        let command = match &mut window {
            None => setup.commands.recv().await?,
            Some(browser) => tokio::select! {
                token = browser.wait_for_token() => {
                    if let Some(browser) = window.take() {
                        browser.close().await;
                    }
                    if token.is_some() {
                        return token;
                    }
                    events.log(t("login/browser/closed_window"));
                    events.send(Event::Login(Login::Required));
                    continue;
                }
                command = setup.commands.recv() => {
                    if let Some(browser) = window.take() {
                        browser.close().await;
                    }
                    events.send(Event::Login(Login::Required));
                    command?
                }
            },
        };
        match command {
            Command::Login => open_browser = true,
            Command::LoginElsewhere => login_elsewhere(events),
            Command::LoginAddress(address) => match browser::token_from_address(&address) {
                Some(token) => return Some(token),
                None => events.log(t("login/browser/no_token")),
            },
            Command::Settings(settings) => {
                setup.settings = *settings;
                save(setup.settings.save(&setup.dir));
            }
            Command::Logout | Command::Reload | Command::Switch(_) => {}
        }
    }
}

fn login_elsewhere(events: &Events) {
    events.send(Event::Login(Login::NeedsAddress));
    #[cfg(not(test))]
    if let Err(error) = open::that_detached(browser::login_url()) {
        log::error!("Failed to open the default browser: {error}");
    }
}

struct Miner {
    api: Arc<Api>,
    events: Events,
    pubsub: PubSub,
    user_id: u64,
    campaigns: Vec<Campaign>,
    /// Campaigns that really need a linked account, because claiming didn't work without.
    unclaimable: HashSet<String>,
    /// Finished drops that Twitch only hands out after linking the account.
    waiting_for_link: HashSet<String>,
    /// Games to mine, starting with the most important one.
    wanted: Vec<Game>,
    /// Sorted by how much we'd like to watch them.
    channels: Vec<Channel>,
    watching: Option<u64>,
    /// Channel that was picked by the user.
    pinned: Option<u64>,
    watched: watch::Sender<Option<Watched>>,
    watch_task: JoinHandle<()>,
    /// Moments at which the available drops change. These use the time of day rather than
    /// a timer, so that they're still correct after the computer was suspended.
    triggers: BTreeSet<Time>,
    reload_at: Time,
    replan_at: Option<Instant>,
    progress_check_at: Option<Instant>,
    /// The last time that the progress was known.
    progress_at: Option<Instant>,
    /// The last time that a new minute was confirmed, or that the channel was changed.
    advanced_at: Instant,
}

impl Drop for Miner {
    fn drop(&mut self) {
        self.watch_task.abort();
    }
}

impl Miner {
    async fn run(
        &mut self,
        setup: &mut Setup,
        mut updates: mpsc::UnboundedReceiver<Update>,
        mut reports: mpsc::UnboundedReceiver<bool>,
    ) -> ApiResult<End> {
        self.subscribe();
        let mut tick = interval(Duration::from_secs(1));
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                command = setup.commands.recv() => match command {
                    None => return Ok(End::Exit),
                    Some(Command::Reload) => self.reload_at = Utc::now(),
                    Some(Command::Switch(id)) => {
                        self.pinned = Some(id);
                        self.switch();
                    }
                    Some(Command::Logout) => {
                        self.api.revoke().await?;
                        save(Session::default().save(&setup.dir));
                        self.events.send(Event::Login(Login::LoggedOut));
                        return Ok(End::Restart);
                    }
                    Some(Command::Settings(new)) => {
                        let old = std::mem::replace(&mut setup.settings, *new);
                        let new = &setup.settings;
                        save(new.save(&setup.dir));
                        if (&old.proxy, old.connection_quality) != (&new.proxy, new.connection_quality) {
                            return Ok(End::Restart);
                        }
                        if (old.enable_badges_emotes, old.available_drops_check)
                            != (new.enable_badges_emotes, new.available_drops_check)
                        {
                            self.reload_at = Utc::now();
                        }
                        if (&old.priority, &old.exclude, old.priority_mode, old.mine_unlinked)
                            != (&new.priority, &new.exclude, new.priority_mode, new.mine_unlinked)
                        {
                            self.replan_at = Some(Instant::now() + SETTINGS_DELAY);
                        }
                    }
                    Some(Command::Login | Command::LoginElsewhere | Command::LoginAddress(_)) => {}
                },
                Some(update) = updates.recv() => self.handle_update(update).await?,
                Some(success) = reports.recv() => {
                    if !success {
                        log::info!("Failed to watch the current channel");
                    }
                    self.progress_check_at = Some(Instant::now() + PROGRESS_DELAY);
                }
                _ = tick.tick() => self.tick(&setup.settings, &setup.dir).await?,
            }
        }
    }

    /// Handles everything that's due by now.
    async fn tick(&mut self, settings: &Settings, dir: &Path) -> ApiResult<()> {
        let (now, instant) = (Utc::now(), Instant::now());
        self.pubsub.report();
        let triggered = self.triggers.first().is_some_and(|trigger| *trigger <= now);
        if self.reload_at <= now {
            self.reload(settings).await?;
            self.find_new_campaigns(settings, dir);
            self.replan(settings).await?;
        } else if triggered || self.replan_at.is_some_and(|at| at <= instant) {
            self.replan(settings).await?;
        }
        if self.progress_check_at.is_some_and(|at| at <= instant) {
            self.progress_check_at = None;
            if self.progress_at.is_none_or(|at| at.elapsed() >= PROGRESS_TIMEOUT) {
                self.check_progress().await?;
            }
        }
        let due = |channel: &&Channel| channel.check_at.is_some_and(|at| at <= instant);
        let due: Vec<u64> = self.channels.iter().filter(due).map(|c| c.id).collect();
        if !due.is_empty() {
            self.check_channels(&due, settings).await?;
        }
        Ok(())
    }

    // ---- campaigns

    async fn reload(&mut self, settings: &Settings) -> ApiResult<()> {
        self.events.send(Event::Mood(Mood::Working));
        self.events.status(t("gui/status/fetching_inventory"));
        let answer = self.api.gql(gql::inventory()).await?;
        let inventory = &answer["data"]["currentUser"]["inventory"];
        let list = |value: &Value| value.as_array().cloned().unwrap_or_default();
        let with_id = |value: Value| Some((value["id"].as_str()?.to_owned(), value));
        let awarded: HashMap<String, Time> = list(&inventory["gameEventDrops"])
            .iter()
            .filter_map(|reward| {
                let date = parse_time(reward["lastAwardedAt"].as_str()?).ok()?;
                Some((reward["id"].as_str()?.to_owned(), date))
            })
            .collect();
        let mut data: BTreeMap<String, Value> =
            list(&inventory["dropCampaignsInProgress"]).into_iter().filter_map(with_id).collect();

        self.events.status(t("gui/status/fetching_campaigns"));
        let answer = self.api.gql(gql::campaigns()).await?;
        let available: Vec<(String, Value)> = list(&answer["data"]["currentUser"]["dropCampaigns"])
            .into_iter()
            .filter(|c| matches!(c["status"].as_str(), Some("ACTIVE" | "UPCOMING")))
            .filter_map(with_id)
            .collect();
        let operations: Vec<Value> =
            available.iter().map(|(id, _)| gql::campaign_details(self.user_id, id)).collect();
        let details = self.api.gql_all(&operations).await?;
        for ((id, summary), details) in available.into_iter().zip(details) {
            let details = match details {
                Ok(mut answer) => answer["data"]["user"]["dropCampaign"].take(),
                Err(error) => {
                    log::warn!("Campaign {id} is incomplete: {error}");
                    Value::Null
                }
            };
            let progress = data.remove(&id).unwrap_or_default();
            data.insert(id, merge_json(merge_json(progress, summary), details));
        }

        let now = Utc::now();
        self.campaigns = data
            .values()
            // campaigns without a game can't be mined
            .filter(|campaign| campaign["game"].is_object())
            .filter_map(|data| {
                Campaign::from_json(data, &awarded, settings.enable_badges_emotes)
                    .inspect_err(|error| log::warn!("Skipping a campaign: {error:#}"))
                    .ok()
            })
            .collect();
        self.campaigns.sort_by_key(|c| {
            let date = if c.upcoming(now) { c.starts_at } else { c.ends_at };
            (!c.linked, date, !c.active(now))
        });
        self.reload_at = now + RELOAD_INTERVAL;
        self.events.send(Event::Inventory(self.campaigns.clone()));
        Ok(())
    }

    fn find_new_campaigns(&self, settings: &Settings, dir: &Path) {
        let ids: BTreeSet<String> = self.campaigns.iter().map(|c| c.id.clone()).collect();
        let known = storage::load_known_campaigns(dir);
        if known.as_ref() != Some(&ids) {
            save(storage::save_known_campaigns(dir, &ids));
        }
        // everything is new at the very first start
        let Some(known) = known else { return };
        let is_interesting = |campaign: &&Campaign| {
            let game = &campaign.game.name;
            !known.contains(&campaign.id)
                && !campaign.finished()
                && !settings.exclude.contains(game)
                && (settings.priority.contains(game)
                    || campaign.linked && !settings.priority_mode.is_list_only())
        };
        let new = self.campaigns.iter().filter(is_interesting);
        let mut names: Vec<String> =
            new.map(|campaign| format!("{}: {}", campaign.game.name, campaign.name)).collect();
        if names.is_empty() {
            return;
        }
        for name in &names {
            self.events.log(tf("status/new_campaign", &[("campaign", name)]));
        }
        if names.len() > NEW_CAMPAIGNS_SHOWN {
            let more = (names.len() - NEW_CAMPAIGNS_SHOWN).to_string();
            names.truncate(NEW_CAMPAIGNS_SHOWN);
            names.push(tf("gui/inventory/and_more", &[("amount", &more)]));
        }
        self.events.send(Event::NewCampaigns(names));
    }

    /// Decides what to mine, and collects the channels for it.
    async fn replan(&mut self, settings: &Settings) -> ApiResult<()> {
        self.replan_at = None;
        self.events.send(Event::Mood(Mood::Working));
        for campaign in &mut self.campaigns {
            let allowed = settings.mine_unlinked
                && settings.priority.contains(&campaign.game.name)
                && !self.unclaimable.contains(&campaign.id);
            campaign.allow_unlinked(allowed);
        }
        self.claim_all().await?;
        let now = Utc::now();
        let rules = Rules {
            priority: &settings.priority,
            exclude: &settings.exclude,
            mode: settings.priority_mode,
        };
        self.wanted = wanted_games(&self.campaigns, rules, now);
        let soon = now + RELOAD_INTERVAL;
        self.triggers = self
            .campaigns
            .iter()
            .filter(|c| c.can_earn_before(soon, now))
            .flat_map(|c| c.time_triggers().into_iter().chain(c.deadlines(now)))
            .filter(|trigger| now < *trigger)
            .collect();
        self.gather_channels(settings).await?;
        if self.wanted.is_empty() {
            self.stop_watching();
            self.events.log(t("status/no_campaign"));
            self.events.send(Event::Mood(Mood::Idle));
            self.events.status(t("gui/status/idle"));
        } else {
            self.switch();
        }
        Ok(())
    }

    fn position(&self, drop_id: &str) -> Option<usize> {
        self.campaigns.iter().position(|campaign| campaign.drop(drop_id).is_some())
    }

    async fn claim_all(&mut self) -> ApiResult<()> {
        let now = Utc::now();
        let claimable: Vec<String> = self
            .campaigns
            .iter()
            .filter(|c| !c.upcoming(now))
            .flat_map(|c| c.drops.iter().filter(move |d| c.can_claim(d, now)))
            .map(|d| d.id.clone())
            .collect();
        for drop_id in claimable {
            self.claim(&drop_id).await?;
        }
        Ok(())
    }

    async fn claim(&mut self, drop_id: &str) -> ApiResult<bool> {
        let Some(index) = self.position(drop_id) else {
            return Ok(false);
        };
        let claim_id = self.campaigns[index].drop(drop_id).and_then(|d| d.claim_id.clone());
        let Some(claim_id) = claim_id else {
            return Ok(false);
        };
        let (status, needs_link) = match self.api.gql(gql::claim_drop(&claim_id)).await {
            Ok(answer) => {
                let result = &answer["data"]["claimDropRewards"];
                let needs_link = result["isUserAccountConnected"].as_bool() == Some(false);
                (result["status"].as_str().map(str::to_owned), needs_link)
            }
            Err(ApiError::Unauthorized) => return Err(ApiError::Unauthorized),
            Err(error) => (Some(error.to_string()), false),
        };
        let is_claimed = match status.as_deref() {
            Some("DROP_INSTANCE_ALREADY_CLAIMED") => true,
            // the drop stays unclaimed without a linked account, no matter what this sounds like
            Some("ELIGIBLE_FOR_ALL") => !needs_link,
            _ => false,
        };
        if !is_claimed {
            if !needs_link {
                log::error!("Claiming the drop {drop_id} has potentially failed: {status:?}");
            } else if self.waiting_for_link.insert(drop_id.to_owned()) {
                // it's tried again regularly, but there's no need to repeat this
                let campaign = &self.campaigns[index];
                let reward = campaign.drop(drop_id).map(|d| d.rewards_text()).unwrap_or_default();
                let values = [("game", campaign.game.name.as_str()), ("drop", reward.as_str())];
                self.events.log(tf("status/link_to_claim", &values));
            }
            let campaign = &mut self.campaigns[index];
            if !campaign.linked && campaign.eligible {
                // don't waste any more time, other games may be waiting
                self.unclaimable.insert(campaign.id.clone());
                campaign.allow_unlinked(false);
                let text = tf("status/link_required", &[("game", &campaign.game.name)]);
                self.events.log(text);
            }
            return Ok(false);
        }
        let campaign = &mut self.campaigns[index];
        campaign.mark_claimed(drop_id);
        let reward = campaign.drop(drop_id).map(|d| d.rewards_text()).unwrap_or_default();
        let count = format!("({}/{})", campaign.claimed_drops(), campaign.drops.len());
        let game = campaign.game.name.clone();
        self.events.send(Event::Campaign(Box::new(campaign.clone())));
        let text = format!("{game} {reward} {count}");
        self.events.log(tf("status/claimed_drop", &[("drop", &text)]));
        self.events.send(Event::Claimed { game, reward: format!("{reward} {count}") });
        Ok(true)
    }

    // ---- channels

    fn subscribe(&mut self) {
        let mut topics = BTreeSet::from([
            format!("user-drop-events.{}", self.user_id),
            format!("onsite-notifications.{}", self.user_id),
        ]);
        for channel in &self.channels {
            topics.insert(format!("video-playback-by-id.{}", channel.id));
            topics.insert(format!("broadcast-settings-update.{}", channel.id));
        }
        self.pubsub.set_topics(&topics);
    }

    fn rank(&self, channel: &Channel) -> usize {
        let game = channel.game();
        let position = game.and_then(|game| self.wanted.iter().position(|wanted| wanted == game));
        position.unwrap_or(usize::MAX)
    }

    async fn gather_channels(&mut self, settings: &Settings) -> ApiResult<()> {
        self.events.status(t("gui/status/gathering"));
        let now = Utc::now();
        let mut channels: Vec<Channel> = Vec::new();
        let mut open_games: Vec<&Game> = Vec::new();
        for campaign in &self.campaigns {
            if !self.wanted.contains(&campaign.game)
                || !campaign.can_earn_before(now + RELOAD_INTERVAL, now)
            {
                continue;
            }
            if campaign.allowed_channels.is_empty() {
                if !open_games.contains(&&campaign.game) {
                    open_games.push(&campaign.game);
                }
                continue;
            }
            for allowed in &campaign.allowed_channels {
                if !channels.iter().any(|c| c.id == allowed.id) {
                    channels.push(Channel::from_acl(allowed));
                }
            }
        }
        self.fetch_streams(&mut channels, settings).await?;
        let operations: Vec<Value> =
            open_games.iter().map(|g| gql::game_directory(&g.slug, CHANNELS_PER_GAME)).collect();
        for (game, answer) in open_games.iter().zip(self.api.gql_all(&operations).await?) {
            let answer = match answer {
                Ok(answer) => answer,
                Err(error) => {
                    log::error!("Couldn't get the channels for {}: {error}", game.name);
                    continue;
                }
            };
            let streams = answer["data"]["game"]["streams"]["edges"].as_array();
            for stream in streams.into_iter().flatten() {
                if let Some(channel) = Channel::from_directory(&stream["node"])
                    && !channels.iter().any(|c| c.id == channel.id)
                {
                    channels.push(channel);
                }
            }
        }
        for channel in &mut channels {
            if let Some(known) = self.channels.iter().find(|c| c.id == channel.id) {
                channel.check_at = known.check_at;
                channel.avoid_until = known.avoid_until;
            }
        }
        channels.sort_by_cached_key(|c| {
            (self.rank(c), !c.acl_based, std::cmp::Reverse(c.viewers().map_or(0, |v| v + 1)))
        });
        channels.truncate(MAX_CHANNELS);
        self.channels = channels;
        self.events.send(Event::Channels(self.channels.iter().map(Channel::row).collect()));
        self.subscribe();
        Ok(())
    }

    /// Requests the current state of the streams of all given channels.
    async fn fetch_streams(&self, channels: &mut [Channel], settings: &Settings) -> ApiResult<()> {
        let operations: Vec<Value> = channels.iter().map(|c| gql::stream_info(&c.login)).collect();
        for (channel, answer) in channels.iter_mut().zip(self.api.gql_all(&operations).await?) {
            match answer {
                Ok(answer) => channel.update(&answer, !settings.available_drops_check),
                Err(error) => log::warn!("No stream information for {}: {error}", channel.login),
            }
        }
        if !settings.available_drops_check {
            return Ok(());
        }
        let now = Utc::now();
        let online: Vec<&mut Channel> =
            channels.iter_mut().filter(|c| c.stream.is_some()).collect();
        let operations: Vec<Value> = online.iter().map(|c| gql::available_drops(c.id)).collect();
        for (channel, answer) in online.into_iter().zip(self.api.gql_all(&operations).await?) {
            let Ok(answer) = answer else { continue };
            let available = answer["data"]["channel"]["viewerDropCampaigns"].as_array();
            let target = Target { ignore_game: true, ..channel.target() };
            let enabled = available.into_iter().flatten().any(|available| {
                let id = available["id"].as_str();
                self.campaigns
                    .iter()
                    .any(|c| Some(c.id.as_str()) == id && c.can_earn(Some(target), now))
            });
            if let Some(stream) = &mut channel.stream {
                stream.drops_enabled = enabled;
            }
        }
        Ok(())
    }

    fn channel(&self, id: Option<u64>) -> Option<&Channel> {
        self.channels.iter().find(|c| Some(c.id) == id)
    }

    /// The channel can be used to earn something that the user wants.
    fn can_watch(&self, channel: &Channel) -> bool {
        let Some(stream) = &channel.stream else {
            return false;
        };
        let wanted = stream.drops_enabled
            && stream.game.as_ref().is_some_and(|game| self.wanted.contains(game));
        let now = Utc::now();
        self.campaigns.iter().any(|campaign| {
            (wanted || campaign.game.is_special()) && campaign.can_earn(Some(channel.target()), now)
        })
    }

    fn is_avoided(channel: &Channel) -> bool {
        channel.avoid_until.is_some_and(|until| Instant::now() < until)
    }

    /// The channel is a better choice than the current one.
    fn should_switch(&self, channel: &Channel) -> bool {
        if !self.can_watch(channel) || Some(channel.id) == self.watching {
            return false;
        }
        let Some(current) = self.channel(self.watching).filter(|c| self.can_watch(c)) else {
            return true;
        };
        if self.pinned == Some(current.id) {
            return false;
        }
        let key = |c: &Channel| (Self::is_avoided(c), self.rank(c), !c.acl_based);
        key(channel) < key(current)
    }

    /// Picks the best channel to watch.
    fn switch(&mut self) {
        if self.channel(self.pinned).is_none_or(|channel| !self.can_watch(channel)) {
            self.pinned = None;
        }
        let candidates = self.channels.iter().filter(|c| self.can_watch(c));
        let best = candidates.min_by_key(|c| (Self::is_avoided(c), self.rank(c), !c.acl_based));
        let current = self.channel(self.watching).filter(|c| self.can_watch(c));
        let choice = match (self.pinned, best, current) {
            (Some(pinned), _, _) => Some(pinned),
            // only change the channel for a good reason
            (None, Some(best), Some(current)) if !self.should_switch(best) => Some(current.id),
            (None, best, _) => best.map(|c| c.id),
        };
        match choice {
            Some(id) => self.watch(id),
            None => {
                self.stop_watching();
                self.events.log(t("status/no_channel"));
                self.events.send(Event::Mood(Mood::Idle));
                self.events.status(t("gui/status/idle"));
            }
        }
    }

    fn watch(&mut self, id: u64) {
        let Some(channel) = self.channel(Some(id)) else {
            return;
        };
        let Some(stream) = &channel.stream else {
            return;
        };
        let watched = Watched { login: channel.login.clone(), broadcast_id: stream.broadcast_id };
        let status = tf("status/watching", &[("channel", channel.name())]);
        if self.watching != Some(id) {
            self.events.log(&status);
            self.watching = Some(id);
            self.advanced_at = Instant::now();
            self.progress_at = None;
        }
        self.watched.send_if_modified(|current| {
            let changed = current.as_ref() != Some(&watched);
            *current = Some(watched);
            changed
        });
        self.events.send(Event::Mood(Mood::Mining));
        self.events.status(status);
        self.events.send(Event::Watching(Some(id)));
        self.show_progress(false);
    }

    fn stop_watching(&mut self) {
        self.watching = None;
        self.watched.send_replace(None);
        self.progress_check_at = None;
        self.events.send(Event::Watching(None));
        self.events.send(Event::Progress(None));
    }

    async fn check_channels(&mut self, ids: &[u64], settings: &Settings) -> ApiResult<()> {
        let mut updated: Vec<Channel> =
            self.channels.iter().filter(|c| ids.contains(&c.id)).cloned().collect();
        self.fetch_streams(&mut updated, settings).await?;
        for mut channel in updated {
            channel.check_at = None;
            self.replace_channel(channel);
        }
        Ok(())
    }

    /// Stores a changed channel, and reacts to the change.
    fn replace_channel(&mut self, channel: Channel) {
        let Some(index) = self.channels.iter().position(|c| c.id == channel.id) else {
            return;
        };
        let was_online = self.channels[index].stream.is_some();
        self.events.send(Event::Channel(channel.row()));
        self.channels[index] = channel;
        let channel = &self.channels[index];
        let (id, name) = (channel.id, channel.name().to_owned());
        if self.watching == Some(id) {
            if !self.can_watch(channel) {
                if channel.stream.is_none() {
                    self.events.log(tf("status/goes_offline", &[("channel", &name)]));
                }
                self.switch();
            }
        } else if self.should_switch(channel) {
            if !was_online {
                self.events.log(tf("status/goes_online", &[("channel", &name)]));
            }
            self.switch();
        }
    }

    // ---- progress

    /// The campaign that's most likely being progressed right now.
    fn active_campaign(&self) -> Option<usize> {
        let target = self.channel(self.watching)?.target();
        let now = Utc::now();
        (0..self.campaigns.len())
            .filter(|index| self.campaigns[*index].can_earn(Some(target), now))
            .min_by_key(|index| {
                let campaign = &self.campaigns[*index];
                (!campaign.can_finish(now), campaign.remaining_minutes())
            })
    }

    /// Tells the user interface about the drop that's being earned.
    fn show_progress(&mut self, confirmed: bool) {
        if confirmed {
            self.progress_at = Some(Instant::now());
        }
        let current = self.active_campaign().map(|index| &self.campaigns[index]);
        let progress = current.and_then(|campaign| {
            let drop = campaign.first_drop(Utc::now())?;
            Some((campaign.id.clone(), drop.id.clone()))
        });
        self.events.send(Event::Progress(progress));
    }

    fn can_earn_now(&self, index: usize, drop_id: &str) -> bool {
        let target = self.channel(self.watching).map(Channel::target);
        let campaign = &self.campaigns[index];
        target.is_some()
            && campaign
                .drop(drop_id)
                .is_some_and(|drop| campaign.can_earn_drop(drop, target, Utc::now()))
    }

    /// Applies the minutes reported by Twitch. Returns false if they're for something else.
    fn update_minutes(&mut self, drop_id: &str, minutes: i64) -> bool {
        let Some(index) = self.position(drop_id).filter(|i| self.can_earn_now(*i, drop_id)) else {
            return false;
        };
        let campaign = &mut self.campaigns[index];
        let confirmed = |c: &Campaign| c.drop(drop_id).map_or(0, |d| d.confirmed_minutes());
        let before = confirmed(campaign);
        campaign.update_minutes(drop_id, minutes);
        if confirmed(campaign) > before {
            self.advanced_at = Instant::now();
        }
        log::info!("Progress of {}: {minutes} minutes", campaign.name);
        self.events.send(Event::Campaign(Box::new(campaign.clone())));
        self.show_progress(true);
        true
    }

    /// Used whenever Twitch doesn't report the progress on its own.
    async fn check_progress(&mut self) -> ApiResult<()> {
        let Some(channel_id) = self.watching else {
            return Ok(());
        };
        if self.advanced_at.elapsed() >= STALL_TIMEOUT {
            self.leave_stalled_channel(channel_id);
            return Ok(());
        }
        let session = self.current_drop(channel_id).await?;
        if let Some((drop_id, minutes)) = session
            && self.update_minutes(&drop_id, minutes)
        {
            return Ok(());
        }
        // assume that there was some progress, and count it on our own for a while
        let target = self.channel(self.watching).map(Channel::target);
        let Some(index) = self.active_campaign() else {
            log::info!("The current drop couldn't be determined");
            return Ok(());
        };
        let mut campaign = self.campaigns[index].clone();
        let limit_reached = campaign.bump_minutes(target, Utc::now());
        self.events.send(Event::Campaign(Box::new(campaign.clone())));
        self.campaigns[index] = campaign;
        self.show_progress(true);
        if limit_reached {
            self.leave_stalled_channel(channel_id);
        }
        Ok(())
    }

    /// Switches to a different channel, if there's one.
    fn leave_stalled_channel(&mut self, id: u64) {
        if let Some(channel) = self.channels.iter_mut().find(|c| c.id == id) {
            channel.avoid_until = Some(Instant::now() + AVOID_TIME);
            let text = tf("status/no_progress", &[("channel", channel.name())]);
            self.events.log(text);
        }
        self.advanced_at = Instant::now();
        self.pinned = None;
        // a fresh inventory corrects all minutes that were only assumed
        self.reload_at = Utc::now();
    }

    async fn current_drop(&self, channel_id: u64) -> ApiResult<Option<(String, i64)>> {
        match self.api.gql(gql::current_drop(channel_id)).await {
            Ok(answer) => {
                let session = &answer["data"]["currentUser"]["dropCurrentSession"];
                let minutes = session["currentMinutesWatched"].as_i64();
                Ok(session["dropID"].as_str().map(str::to_owned).zip(minutes))
            }
            Err(ApiError::Gql(error)) => {
                log::info!("No progress available: {error}");
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }

    // ---- live updates

    async fn handle_update(&mut self, update: Update) -> ApiResult<()> {
        let Some((topic, id)) = update.topic.rsplit_once('.') else {
            return Ok(());
        };
        let kind = update.message["type"].as_str().unwrap_or_default();
        let data = &update.message["data"];
        match (topic, kind) {
            ("user-drop-events", "drop-progress") => {
                let minutes = data["current_progress_min"].as_i64();
                if let (Some(drop_id), Some(minutes)) = (data["drop_id"].as_str(), minutes) {
                    self.update_minutes(drop_id, minutes);
                }
            }
            ("user-drop-events", "drop-claim") => {
                if let (Some(drop_id), Some(claim_id)) =
                    (data["drop_id"].as_str(), data["drop_instance_id"].as_str())
                {
                    self.handle_claim(drop_id, claim_id).await?;
                }
            }
            ("onsite-notifications", "create-notification") => {
                let notification = &data["notification"];
                let rewards = [
                    "user_drop_reward_reminder_notification",
                    "quests_viewer_reward_campaign_earned_emote",
                ];
                if notification["type"].as_str().is_some_and(|kind| rewards.contains(&kind)) {
                    self.reload_at = Utc::now();
                    if let Some(id) = notification["id"].as_str()
                        && let Err(error) = self.api.gql(gql::delete_notification(id)).await
                    {
                        log::info!("The notification couldn't be removed: {error}");
                    }
                }
            }
            ("video-playback-by-id" | "broadcast-settings-update", _) => {
                let id: Option<u64> = id.parse().ok();
                let channel = self.channels.iter().find(|c| Some(c.id) == id);
                if let Some(channel) = channel.cloned() {
                    self.handle_channel_update(channel, topic, kind, &update.message);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn handle_channel_update(
        &mut self,
        mut channel: Channel,
        topic: &str,
        kind: &str,
        message: &Value,
    ) {
        match (topic, kind, &mut channel.stream) {
            ("video-playback-by-id", "viewcount", Some(stream)) => {
                stream.viewers = message["viewers"].as_u64().unwrap_or(stream.viewers);
            }
            ("video-playback-by-id", "stream-down", _) => {
                channel.stream = None;
                channel.check_at = None;
            }
            // Also wait after a changed title or game, because there may be more changes.
            ("broadcast-settings-update", ..)
            | ("video-playback-by-id", "stream-up", _)
            | ("video-playback-by-id", "viewcount", None) => {
                channel.check_at.get_or_insert(Instant::now() + ONLINE_DELAY);
            }
            _ => return,
        }
        self.replace_channel(channel);
    }

    async fn handle_claim(&mut self, drop_id: &str, claim_id: &str) -> ApiResult<()> {
        let Some(index) = self.position(drop_id) else {
            log::error!("Received a claim for an unknown drop: {drop_id}");
            self.reload_at = Utc::now();
            return Ok(());
        };
        if let Some(drop) = self.campaigns[index].drop_mut(drop_id) {
            drop.claim_id = Some(claim_id.to_owned());
        }
        self.claim(drop_id).await?;
        self.advanced_at = Instant::now();
        let target = self.channel(self.watching).map(Channel::target);
        if target.is_none() || !self.campaigns[index].can_earn(target, Utc::now()) {
            self.reload_at = Utc::now();
            return Ok(());
        }
        // wait until Twitch is ready for the next drop
        sleep(CLAIM_DELAY).await;
        for _ in 0..8 {
            let current = match self.watching {
                Some(channel_id) => self.current_drop(channel_id).await?,
                None => None,
            };
            if current.is_none_or(|(id, _)| id != drop_id) {
                break;
            }
            sleep(CLAIM_DELAY / 2).await;
        }
        self.show_progress(false);
        // watch again right away
        self.watched.send_modify(|_| {});
        Ok(())
    }
}
