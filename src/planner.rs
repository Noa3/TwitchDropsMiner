//! Decides which games should be mined, and in which order.

use std::collections::BTreeSet;

use chrono::Duration;
use serde::{Deserialize, Serialize};

use crate::model::{Campaign, Game, Time};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriorityMode {
    #[default]
    PriorityOnly,
    /// Only the priority list, but in the order in which the campaigns end.
    PriorityEndingSoonest,
    EndingSoonest,
    #[serde(rename = "low_availability")]
    LowAvailabilityFirst,
}

impl PriorityMode {
    /// Games that aren't on the priority list are ignored.
    pub fn is_list_only(self) -> bool {
        matches!(self, Self::PriorityOnly | Self::PriorityEndingSoonest)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Rules<'a> {
    pub priority: &'a [String],
    pub exclude: &'a BTreeSet<String>,
    pub mode: PriorityMode,
}

/// Returns the games to mine, starting with the most important one.
///
/// Campaigns that can't be completed in time are only used if there's nothing else to mine.
pub fn wanted_games(campaigns: &[Campaign], rules: Rules, now: Time) -> Vec<Game> {
    let rank = |campaign: &Campaign| {
        let position = rules.priority.iter().position(|name| *name == campaign.game.name);
        position.unwrap_or(usize::MAX)
    };
    let mut candidates: Vec<&Campaign> = campaigns
        .iter()
        .filter(|c| !rules.exclude.contains(&c.game.name))
        .filter(|c| !rules.mode.is_list_only() || rank(c) != usize::MAX)
        .filter(|c| c.can_earn_before(now + Duration::hours(1), now))
        .collect();
    match rules.mode {
        PriorityMode::PriorityOnly => {}
        PriorityMode::EndingSoonest | PriorityMode::PriorityEndingSoonest => {
            candidates.sort_by_key(|c| c.ends_at);
        }
        PriorityMode::LowAvailabilityFirst => {
            candidates.sort_by(|a, b| a.availability(now).total_cmp(&b.availability(now)));
        }
    }
    // the sort is stable, so games without a priority keep the order from above
    if rules.mode != PriorityMode::PriorityEndingSoonest {
        candidates.sort_by_key(|c| rank(c));
    }
    if candidates.iter().any(|c| c.can_finish(now)) {
        candidates.retain(|c| c.can_finish(now));
    }
    let mut games: Vec<Game> = Vec::new();
    for campaign in candidates {
        if !games.contains(&campaign.game) {
            games.push(campaign.game.clone());
        }
    }
    games
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::tests::{at, campaign};

    fn plan(
        campaigns: &[Campaign],
        priority: &[&str],
        exclude: &[&str],
        mode: PriorityMode,
    ) -> Vec<String> {
        let priority: Vec<String> = priority.iter().map(|name| name.to_string()).collect();
        let exclude: BTreeSet<String> = exclude.iter().map(|name| name.to_string()).collect();
        let rules = Rules { priority: &priority, exclude: &exclude, mode };
        let games = wanted_games(campaigns, rules, at(0));
        games.into_iter().map(|game| game.name).collect()
    }

    #[test]
    fn follows_the_priority_list() {
        let all = [
            campaign("A", 900, &[("a", 60, 0, "")]),
            campaign("B", 600, &[("b", 60, 0, "")]),
            campaign("C", 300, &[("c", 60, 0, "")]),
        ];
        assert_eq!(plan(&all, &["C", "A"], &[], PriorityMode::PriorityOnly), ["C", "A"]);
        assert_eq!(plan(&all, &["A"], &[], PriorityMode::EndingSoonest), ["A", "C", "B"]);
        assert!(plan(&all, &[], &[], PriorityMode::PriorityOnly).is_empty());
    }

    #[test]
    fn the_priority_list_can_be_sorted_by_time() {
        let all = [
            campaign("A", 900, &[("a", 60, 0, "")]),
            campaign("B", 600, &[("b", 60, 0, "")]),
            campaign("C", 300, &[("c", 60, 0, "")]),
        ];
        let mode = PriorityMode::PriorityEndingSoonest;
        assert_eq!(plan(&all, &["A", "C"], &[], mode), ["C", "A"]);
    }

    #[test]
    fn exclusion_beats_priority() {
        let all = [campaign("A", 900, &[("a", 60, 0, "")])];
        assert!(plan(&all, &["A"], &["A"], PriorityMode::EndingSoonest).is_empty());
    }

    #[test]
    fn low_availability_comes_first() {
        let all = [
            campaign("Plenty", 900, &[("a", 30, 0, "")]),
            campaign("Tight", 1000, &[("b", 800, 0, "")]),
        ];
        let mode = PriorityMode::LowAvailabilityFirst;
        assert_eq!(plan(&all, &[], &[], mode), ["Tight", "Plenty"]);
    }

    #[test]
    fn unfinishable_campaigns_are_the_last_resort() {
        let late = campaign("Late", 120, &[("a", 300, 0, "")]);
        let fine = campaign("Fine", 600, &[("b", 60, 0, "")]);
        let mode = PriorityMode::PriorityOnly;
        let both = [late.clone(), fine];
        assert_eq!(plan(&both, &["Late", "Fine"], &[], mode), ["Fine"]);
        assert_eq!(plan(&[late], &["Late", "Fine"], &[], mode), ["Late"]);
    }
}
