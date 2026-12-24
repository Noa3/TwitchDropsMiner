//! Games, campaigns and drops, together with the rules for what can be earned.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result, anyhow};
use chrono::{DateTime, Duration, Utc};
use serde_json::Value;

pub type Time = DateTime<Utc>;

/// Minutes that may be counted without Twitch confirming them.
pub const MAX_EXTRA_MINUTES: i64 = 15;
/// A drop this close to being completable in time still counts as completable.
const FINISH_MARGIN_MINUTES: i64 = 5;
/// Finished drops can still be claimed for this long after their campaign ended.
const CLAIM_GRACE_HOURS: i64 = 24;

fn text<'a>(data: &'a Value, key: &str) -> Result<&'a str> {
    data[key].as_str().ok_or_else(|| anyhow!("missing text field '{key}'"))
}

pub fn parse_time(value: &str) -> Result<Time> {
    Ok(DateTime::parse_from_rfc3339(value)
        .with_context(|| format!("invalid timestamp '{value}'"))?
        .with_timezone(&Utc))
}

fn time(data: &Value, key: &str) -> Result<Time> {
    parse_time(text(data, key)?)
}

/// Twitch sends numeric IDs both as numbers and as strings.
pub fn parse_id(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

/// Size of the images of games, in pixels.
pub const BOX_ART_SIZE: (u32, u32) = (216, 288);

/// Replaces the dimensions in ".../game_id-285x380.jpg", which makes Twitch resize the image.
fn box_art_url(url: &str) -> String {
    let is_number = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
    if let Some((stem, extension)) = url.rsplit_once('.')
        && let Some((base, size)) = stem.rsplit_once('-')
        && let Some((width, height)) = size.split_once('x')
        && is_number(width)
        && is_number(height)
    {
        let (width, height) = BOX_ART_SIZE;
        return format!("{base}-{width}x{height}.{extension}");
    }
    url.to_owned()
}

/// Converts a game name into the form used in directory URLs.
fn slugify(name: &str) -> String {
    let mut slug = String::with_capacity(name.len());
    for c in name.to_lowercase().chars().filter(|c| *c != '\'') {
        if c.is_alphanumeric() || c == '_' {
            slug.push(c);
        } else if !slug.is_empty() && !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_end_matches('-').to_owned()
}

#[derive(Debug, Clone)]
pub struct Game {
    pub id: u64,
    pub name: String,
    pub slug: String,
}

impl PartialEq for Game {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for Game {}

impl Game {
    /// Campaigns of these "games" can be earned on any channel.
    const SPECIAL_IDS: [u64; 2] = [509_663, 509_672];

    pub fn from_json(data: &Value) -> Option<Self> {
        let id = parse_id(&data["id"])?;
        let name = [&data["displayName"], &data["name"]]
            .into_iter()
            .filter_map(Value::as_str)
            .find(|name| !name.is_empty())?
            .to_owned();
        let slug = match data["slug"].as_str() {
            Some(slug) => slug.to_owned(),
            None => slugify(&name),
        };
        Some(Self { id, name, slug })
    }

    pub fn is_special(&self) -> bool {
        Self::SPECIAL_IDS.contains(&self.id)
    }
}

#[derive(Debug, Clone)]
pub struct Benefit {
    pub id: String,
    pub name: String,
    pub image_url: String,
    pub badge_or_emote: bool,
}

impl Benefit {
    fn from_json(data: &Value) -> Option<Self> {
        Some(Self {
            id: data["id"].as_str()?.to_owned(),
            name: data["name"].as_str().unwrap_or_default().to_owned(),
            image_url: data["imageAssetURL"].as_str().unwrap_or_default().to_owned(),
            badge_or_emote: matches!(data["distributionType"].as_str(), Some("BADGE" | "EMOTE")),
        })
    }
}

#[derive(Debug, Clone)]
pub struct TimedDrop {
    pub id: String,
    pub benefits: Vec<Benefit>,
    pub starts_at: Time,
    pub ends_at: Time,
    pub claim_id: Option<String>,
    pub claimed: bool,
    pub preconditions: Vec<String>,
    pub required_minutes: i64,
    /// Minutes confirmed by Twitch.
    real_minutes: i64,
    /// Minutes counted locally while Twitch isn't reporting any progress.
    extra_minutes: i64,
}

impl TimedDrop {
    fn from_json(data: &Value, awarded: &HashMap<String, Time>) -> Result<Self> {
        let benefits: Vec<Benefit> = data["benefitEdges"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|edge| Benefit::from_json(&edge["benefit"]))
            .collect();
        let starts_at = time(data, "startAt")?;
        let ends_at = time(data, "endAt")?;
        let required_minutes = data["requiredMinutesWatched"].as_i64().unwrap_or(0);
        let own = &data["self"];
        let claimed = if own.is_object() {
            own["isClaimed"].as_bool().unwrap_or(false)
        } else {
            // Without any progress data, the award dates of the benefits tell with pretty good
            // certainty if the drop was claimed: they have to be from while it was active.
            let mut dates = benefits.iter().filter_map(|b| awarded.get(&b.id)).peekable();
            dates.peek().is_some() && dates.all(|date| starts_at <= *date && *date < ends_at)
        };
        Ok(Self {
            id: text(data, "id")?.to_owned(),
            benefits,
            starts_at,
            ends_at,
            claim_id: own["dropInstanceID"].as_str().map(str::to_owned),
            claimed,
            preconditions: data["preconditionDrops"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|drop| drop["id"].as_str().map(str::to_owned))
                .collect(),
            required_minutes,
            // claimed drops may report inconsistent minutes
            real_minutes: if claimed {
                required_minutes
            } else {
                own["currentMinutesWatched"].as_i64().unwrap_or(0)
            },
            extra_minutes: 0,
        })
    }

    pub fn current_minutes(&self) -> i64 {
        self.real_minutes + self.extra_minutes
    }

    /// The minutes that were reported by Twitch.
    pub fn confirmed_minutes(&self) -> i64 {
        self.real_minutes
    }

    pub fn remaining_minutes(&self) -> i64 {
        (self.required_minutes - self.current_minutes()).max(0)
    }

    pub fn progress(&self) -> f32 {
        if self.required_minutes <= 0 {
            return 0.0;
        }
        (self.current_minutes() as f32 / self.required_minutes as f32).clamp(0.0, 1.0)
    }

    pub fn rewards_text(&self) -> String {
        let names: Vec<&str> = self.benefits.iter().map(|b| b.name.as_str()).collect();
        names.join(", ")
    }

    fn add_minutes(&mut self, delta: i64) {
        if !self.claimed {
            self.real_minutes = (self.real_minutes + delta).clamp(0, self.required_minutes.max(0));
            self.extra_minutes = 0;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AclChannel {
    pub id: u64,
    pub login: String,
    pub display_name: Option<String>,
}

/// The channel that a campaign is checked against.
#[derive(Debug, Clone, Copy)]
pub struct Target<'a> {
    pub channel_id: u64,
    pub game: Option<&'a Game>,
    /// Only check if the channel participates, no matter what it's streaming right now.
    pub ignore_game: bool,
}

#[derive(Debug, Clone)]
pub struct Campaign {
    pub id: String,
    pub name: String,
    pub game: Game,
    pub link_url: String,
    pub image_url: String,
    pub starts_at: Time,
    pub ends_at: Time,
    /// Twitch says that the account is linked to the game, or that's not necessary.
    pub linked: bool,
    /// The account is able to earn drops from this campaign.
    pub eligible: bool,
    badge_or_emote: bool,
    pub allowed_channels: Vec<AclChannel>,
    pub drops: Vec<TimedDrop>,
    valid: bool,
}

impl Campaign {
    pub fn from_json(
        data: &Value,
        awarded: &HashMap<String, Time>,
        badges_enabled: bool,
    ) -> Result<Self> {
        let name = text(data, "name")?.to_owned();
        let drops = data["timeBasedDrops"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|drop| TimedDrop::from_json(drop, awarded))
            .collect::<Result<Vec<_>>>()
            .with_context(|| format!("campaign '{name}'"))?;
        let allow = &data["allow"];
        let allowed_channels = if allow["isEnabled"].as_bool().unwrap_or(true) {
            allow["channels"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|channel| {
                    Some(AclChannel {
                        id: parse_id(&channel["id"])?,
                        login: channel["name"].as_str()?.to_owned(),
                        display_name: channel["displayName"].as_str().map(str::to_owned),
                    })
                })
                .collect()
        } else {
            Vec::new()
        };
        let badge_or_emote = drops.iter().flat_map(|d| &d.benefits).any(|b| b.badge_or_emote);
        // campaigns with badges and emotes never have an account to link
        let linked = if badge_or_emote {
            badges_enabled
        } else {
            data["self"]["isAccountConnected"].as_bool().unwrap_or(false)
        };
        Ok(Self {
            id: text(data, "id")?.to_owned(),
            game: Game::from_json(&data["game"]).context("campaign without a game")?,
            link_url: data["accountLinkURL"].as_str().unwrap_or_default().to_owned(),
            image_url: box_art_url(data["game"]["boxArtURL"].as_str().unwrap_or_default()),
            starts_at: time(data, "startAt")?,
            ends_at: time(data, "endAt")?,
            linked,
            eligible: linked,
            badge_or_emote,
            valid: data["status"].as_str() != Some("EXPIRED"),
            allowed_channels,
            drops,
            name,
        })
    }

    /// Some games never show up as linked on Twitch, but still hand out their drops.
    pub fn allow_unlinked(&mut self, allowed: bool) {
        self.eligible = self.linked || (allowed && !self.badge_or_emote);
    }

    pub fn active(&self, now: Time) -> bool {
        self.valid && self.starts_at <= now && now < self.ends_at
    }

    pub fn upcoming(&self, now: Time) -> bool {
        self.valid && now < self.starts_at
    }

    pub fn expired(&self, now: Time) -> bool {
        !self.valid || self.ends_at <= now
    }

    /// Everything that can be earned by watching has been claimed.
    pub fn finished(&self) -> bool {
        self.drops.iter().all(|d| d.claimed || d.required_minutes <= 0)
    }

    pub fn claimed_drops(&self) -> usize {
        self.drops.iter().filter(|d| d.claimed).count()
    }

    pub fn progress(&self) -> f32 {
        if self.drops.is_empty() {
            return 0.0;
        }
        self.drops.iter().map(TimedDrop::progress).sum::<f32>() / self.drops.len() as f32
    }

    pub fn drop(&self, id: &str) -> Option<&TimedDrop> {
        self.drops.iter().find(|d| d.id == id)
    }

    pub fn drop_mut(&mut self, id: &str) -> Option<&mut TimedDrop> {
        self.drops.iter_mut().find(|d| d.id == id)
    }

    /// Adds up the minutes of a drop and the longest chain of drops required before it.
    fn chain_minutes(&self, drop: &TimedDrop, minutes: fn(&TimedDrop) -> i64) -> i64 {
        fn walk(
            campaign: &Campaign,
            drop: &TimedDrop,
            minutes: fn(&TimedDrop) -> i64,
            depth: usize,
        ) -> i64 {
            let before = drop
                .preconditions
                .iter()
                .filter(|_| depth > 0)
                .filter_map(|id| campaign.drop(id))
                .map(|required| walk(campaign, required, minutes, depth - 1))
                .max();
            minutes(drop) + before.unwrap_or(0)
        }
        walk(self, drop, minutes, self.drops.len())
    }

    pub fn required_minutes(&self) -> i64 {
        let minutes = |d| self.chain_minutes(d, |d| d.required_minutes);
        self.drops.iter().map(minutes).max().unwrap_or(0)
    }

    pub fn remaining_minutes(&self) -> i64 {
        let minutes = |d| self.chain_minutes(d, TimedDrop::remaining_minutes);
        self.drops.iter().map(minutes).max().unwrap_or(0)
    }

    /// How many times over the remaining drops fit into the time that's left.
    pub fn availability(&self, now: Time) -> f64 {
        self.drops
            .iter()
            .filter(|d| d.required_minutes > 0 && now < d.ends_at)
            .filter_map(|d| {
                let remaining = self.chain_minutes(d, TimedDrop::remaining_minutes);
                let left = (d.ends_at - now).num_seconds() as f64 / 60.0;
                (remaining > 0).then(|| left / remaining as f64)
            })
            .fold(f64::INFINITY, f64::min)
    }

    /// Checks everything about a drop, besides the time and the campaign itself.
    fn drop_is_open(&self, drop: &TimedDrop) -> bool {
        let is_done = |id: &String| self.drop(id).is_none_or(|d| d.claimed);
        let is_required =
            || self.drops.iter().any(|d| !d.claimed && d.preconditions.contains(&drop.id));
        !drop.claimed
            && drop.required_minutes > 0
            && drop.extra_minutes < MAX_EXTRA_MINUTES
            && drop.preconditions.iter().all(is_done)
            && (!drop.benefits.is_empty() || is_required())
    }

    fn accepts(&self, target: Option<Target>, now: Time) -> bool {
        self.eligible
            && self.active(now)
            && target.is_none_or(|target| {
                let allowed = self.allowed_channels.is_empty()
                    || self.allowed_channels.iter().any(|c| c.id == target.channel_id);
                allowed
                    && (target.ignore_game
                        || target.game == Some(&self.game)
                        || self.game.is_special())
            })
    }

    pub fn can_earn_drop(&self, drop: &TimedDrop, target: Option<Target>, now: Time) -> bool {
        self.accepts(target, now)
            && self.drop_is_open(drop)
            && drop.starts_at <= now
            && now < drop.ends_at
    }

    pub fn can_earn(&self, target: Option<Target>, now: Time) -> bool {
        self.drops.iter().any(|d| self.can_earn_drop(d, target, now))
    }

    /// Same as `can_earn`, but includes drops that become available before the given time.
    pub fn can_earn_before(&self, stamp: Time, now: Time) -> bool {
        self.eligible
            && self.valid
            && now < self.ends_at
            && self.starts_at < stamp
            && self
                .drops
                .iter()
                .any(|d| self.drop_is_open(d) && now < d.ends_at && d.starts_at < stamp)
    }

    /// The last moments at which each of the open drops could be started and still be completed.
    fn latest_starts(&self, now: Time) -> impl Iterator<Item = (Time, &TimedDrop)> {
        self.drops
            .iter()
            .filter(move |d| self.drop_is_open(d) && now < d.ends_at.min(self.ends_at))
            .map(|d| {
                let needed = d.remaining_minutes() - FINISH_MARGIN_MINUTES;
                (d.ends_at.min(self.ends_at) - Duration::minutes(needed), d)
            })
    }

    /// At least one of the drops can still be completed before it ends.
    pub fn can_finish(&self, now: Time) -> bool {
        self.latest_starts(now)
            .any(|(latest, drop)| now.max(drop.starts_at).max(self.starts_at) <= latest)
    }

    /// Moments at which the games to mine have to be picked again.
    pub fn deadlines(&self, now: Time) -> HashSet<Time> {
        self.latest_starts(now).map(|(latest, _)| latest).filter(|latest| now < *latest).collect()
    }

    /// Moments at which drops become available or stop being available.
    pub fn time_triggers(&self) -> HashSet<Time> {
        self.drops
            .iter()
            .flat_map(|d| [d.starts_at, d.ends_at])
            .chain([self.starts_at, self.ends_at])
            .collect()
    }

    /// The drop that's going to be completed next.
    pub fn first_drop(&self, now: Time) -> Option<&TimedDrop> {
        self.drops
            .iter()
            .filter(|d| self.can_earn_drop(d, None, now))
            .min_by_key(|d| d.remaining_minutes())
    }

    pub fn can_claim(&self, drop: &TimedDrop, now: Time) -> bool {
        drop.claim_id.is_some()
            && !drop.claimed
            && now < self.ends_at + Duration::hours(CLAIM_GRACE_HOURS)
    }

    pub fn mark_claimed(&mut self, drop_id: &str) {
        if let Some(drop) = self.drop_mut(drop_id) {
            drop.claimed = true;
            drop.real_minutes = drop.required_minutes;
            drop.extra_minutes = 0;
        }
    }

    /// Applies the progress reported for one drop. All drops of a campaign advance together.
    pub fn update_minutes(&mut self, drop_id: &str, minutes: i64) {
        let Some(drop) = self.drop(drop_id) else {
            return;
        };
        let delta = minutes.clamp(0, drop.required_minutes.max(0)) - drop.real_minutes;
        for drop in &mut self.drops {
            drop.add_minutes(delta);
        }
    }

    /// Counts a minute without a confirmation from Twitch.
    /// Returns true once this happened too often, and the channel likely doesn't work.
    pub fn bump_minutes(&mut self, target: Option<Target>, now: Time) -> bool {
        let earning: HashSet<String> = self
            .drops
            .iter()
            .filter(|d| self.can_earn_drop(d, target, now))
            .map(|d| d.id.clone())
            .collect();
        let mut limit_reached = false;
        for drop in self.drops.iter_mut().filter(|d| earning.contains(&d.id)) {
            drop.extra_minutes += 1;
            limit_reached |= drop.extra_minutes >= MAX_EXTRA_MINUTES;
        }
        limit_reached
    }
}

/// Merges two JSON objects, preferring the values of the first one.
pub fn merge_json(primary: Value, secondary: Value) -> Value {
    match (primary, secondary) {
        (Value::Object(mut primary), Value::Object(secondary)) => {
            for (key, value) in secondary {
                let merged = match primary.remove(&key) {
                    Some(existing) => merge_json(existing, value),
                    None => value,
                };
                primary.insert(key, merged);
            }
            Value::Object(primary)
        }
        (Value::Null, secondary) => secondary,
        (primary, _) => primary,
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use serde_json::json;

    pub fn at(minutes: i64) -> Time {
        parse_time("2026-12-24T12:00:00Z").unwrap() + Duration::minutes(minutes)
    }

    fn stamp(minutes: i64) -> String {
        at(minutes).to_rfc3339()
    }

    /// Drops are given as (ID, required minutes, watched minutes, ID of the required drop).
    pub fn campaign(game: &str, ends: i64, drops: &[(&str, i64, i64, &str)]) -> Campaign {
        let drops: Vec<Value> = drops
            .iter()
            .map(|(id, required, watched, before)| {
                let before: Vec<Value> = match *before {
                    "" => vec![],
                    before => vec![json!({"id": before})],
                };
                json!({
                    "id": id, "name": id, "requiredMinutesWatched": required,
                    "startAt": stamp(-60), "endAt": stamp(ends), "preconditionDrops": before,
                    "benefitEdges": [{"benefit": {
                        "id": format!("benefit-{id}"), "name": format!("Reward {id}"),
                        "distributionType": "DIRECT_ENTITLEMENT", "imageAssetURL": "",
                    }}],
                    "self": {
                        "dropInstanceID": null, "isClaimed": false,
                        "currentMinutesWatched": watched,
                    },
                })
            })
            .collect();
        let game_id = game.bytes().fold(7u64, |id, b| id * 31 % 1_000_003 + u64::from(b));
        let data = json!({
            "id": format!("campaign-{game}-{ends}"), "name": game, "status": "ACTIVE",
            "game": {
                "id": game_id.to_string(), "displayName": game,
                "boxArtURL": "https://cdn/boxart/123-285x380.jpg",
            },
            "self": {"isAccountConnected": true}, "accountLinkURL": "https://link",
            "startAt": stamp(-60), "endAt": stamp(ends),
            "allow": {"channels": null, "isEnabled": true}, "timeBasedDrops": drops,
        });
        Campaign::from_json(&data, &HashMap::new(), false).unwrap()
    }

    fn target<'a>(channel_id: u64, game: Option<&'a Game>) -> Option<Target<'a>> {
        Some(Target { channel_id, game, ignore_game: false })
    }

    #[test]
    fn progress_corrections_never_go_below_zero() {
        let mut c = campaign("Game", 600, &[("a", 60, 30, ""), ("b", 120, 5, "")]);
        c.update_minutes("a", 10);
        assert_eq!(c.drop("a").unwrap().current_minutes(), 10);
        assert_eq!(c.drop("b").unwrap().current_minutes(), 0);
        c.update_minutes("a", 999);
        assert_eq!(c.drop("a").unwrap().current_minutes(), 60);
        assert_eq!(c.drop("b").unwrap().current_minutes(), 50);
    }

    #[test]
    fn claimed_drops_keep_their_minutes() {
        let mut c = campaign("Game", 600, &[("a", 60, 60, ""), ("b", 120, 60, "")]);
        c.mark_claimed("a");
        c.update_minutes("b", 40);
        assert_eq!(c.drop("a").unwrap().progress(), 1.0);
        assert_eq!(c.drop("b").unwrap().current_minutes(), 40);
        assert_eq!(c.claimed_drops(), 1);
    }

    #[test]
    fn drops_wait_for_their_preconditions() {
        let mut c = campaign("Game", 600, &[("a", 60, 0, ""), ("b", 30, 0, "a")]);
        assert_eq!(c.first_drop(at(0)).unwrap().id, "a");
        assert_eq!(c.required_minutes(), 90);
        c.mark_claimed("a");
        assert_eq!(c.first_drop(at(0)).unwrap().id, "b");
        assert_eq!(c.remaining_minutes(), 30);
        c.mark_claimed("b");
        assert!(c.finished() && !c.can_earn(None, at(0)));
    }

    #[test]
    fn preconditions_that_require_each_other_do_not_hang() {
        let c = campaign("Game", 600, &[("a", 60, 0, "b"), ("b", 30, 0, "a")]);
        assert!(c.required_minutes() > 0);
        assert!(!c.can_earn(None, at(0)));
    }

    #[test]
    fn channels_need_the_right_game_and_permission() {
        let mut c = campaign("Game", 600, &[("a", 60, 0, "")]);
        let (game, other) = (c.game.clone(), campaign("Other", 600, &[]).game);
        assert!(c.can_earn(target(1, Some(&game)), at(0)));
        assert!(!c.can_earn(target(1, Some(&other)), at(0)));
        assert!(!c.can_earn(target(1, None), at(0)));
        c.allowed_channels = vec![AclChannel { id: 2, login: "two".into(), display_name: None }];
        assert!(!c.can_earn(target(1, Some(&game)), at(0)));
        assert!(c.can_earn(target(2, Some(&game)), at(0)));
        c.game.id = Game::SPECIAL_IDS[0];
        assert!(c.can_earn(target(2, Some(&other)), at(0)));
    }

    #[test]
    fn unconfirmed_minutes_are_limited() {
        let mut c = campaign("Game", 600, &[("a", 60, 0, "")]);
        for _ in 1..MAX_EXTRA_MINUTES {
            assert!(!c.bump_minutes(None, at(0)));
        }
        assert!(c.bump_minutes(None, at(0)));
        assert!(!c.can_earn(None, at(0)));
        // an update from Twitch makes the drop available again
        c.update_minutes("a", 12);
        assert_eq!(c.drop("a").unwrap().current_minutes(), 12);
        assert!(c.can_earn(None, at(0)));
    }

    #[test]
    fn detects_drops_that_cannot_be_finished_in_time() {
        let c = campaign("Game", 120, &[("a", 300, 0, "")]);
        assert!(!c.can_finish(at(0)));
        let c = campaign("Game", 120, &[("a", 300, 0, ""), ("b", 60, 0, "")]);
        assert!(c.can_finish(at(0)));
        // 60 minutes are needed, with a margin of 5 minutes
        assert!(c.can_finish(at(65)) && !c.can_finish(at(66)));
        assert_eq!(c.deadlines(at(0)), HashSet::from([at(65)]));
    }

    #[test]
    fn award_dates_reveal_claimed_drops() {
        let data = json!({
            "id": "a", "name": "a", "startAt": stamp(0), "endAt": stamp(60),
            "requiredMinutesWatched": 30, "preconditionDrops": null,
            "benefitEdges": [{"benefit": {"id": "x", "name": "X", "imageAssetURL": ""}}],
        });
        let claimed = |awarded: &[(&str, i64)]| {
            let awarded = awarded.iter().map(|(id, m)| (id.to_string(), at(*m))).collect();
            TimedDrop::from_json(&data, &awarded).unwrap().claimed
        };
        assert!(claimed(&[("x", 10)]));
        assert!(!claimed(&[("x", -10)]));
        assert!(!claimed(&[("y", 10)]));
        assert!(!claimed(&[]));
    }

    #[test]
    fn claims_are_possible_for_a_day_after_the_end() {
        let mut c = campaign("Game", 60, &[("a", 30, 30, "")]);
        assert!(!c.can_claim(c.drop("a").unwrap(), at(0)));
        c.drop_mut("a").unwrap().claim_id = Some("claim".into());
        assert!(c.can_claim(c.drop("a").unwrap(), at(60 + 23 * 60)));
        assert!(!c.can_claim(c.drop("a").unwrap(), at(60 + 24 * 60)));
    }

    #[test]
    fn names_and_images_are_normalized() {
        assert_eq!(slugify("Tom Clancy's Rainbow Six: Siege!"), "tom-clancys-rainbow-six-siege");
        assert_eq!(slugify("原神 2"), "原神-2");
        assert_eq!(box_art_url("https://cdn/a-b-285x380.jpg"), "https://cdn/a-b-216x288.jpg");
        assert_eq!(box_art_url("https://cdn/a-b.jpg"), "https://cdn/a-b.jpg");
    }

    #[test]
    fn merging_prefers_the_first_object() {
        let merged = merge_json(
            json!({"a": 1, "nested": {"x": 1}, "empty": null}),
            json!({"a": 2, "b": 3, "nested": {"x": 2, "y": 2}, "empty": []}),
        );
        assert_eq!(merged, json!({"a": 1, "b": 3, "nested": {"x": 1, "y": 2}, "empty": []}));
    }
}
