//! The GraphQL operations used by the miner.
//!
//! Twitch identifies these by a hash of the query. When a query changes on the website, only the
//! hash (and possibly the variables) has to be updated here.

use serde_json::{Value, json};

fn persisted(name: &str, hash: &str, variables: Value) -> Value {
    json!({
        "operationName": name,
        "extensions": {"persistedQuery": {"version": 1, "sha256Hash": hash}},
        "variables": variables,
    })
}

/// Stream information of a channel.
pub fn stream_info(login: &str) -> Value {
    persisted(
        "VideoPlayerStreamInfoOverlayChannel",
        "198492e0857f6aedead9665c81c5a06d67b25b58034649687124083ff288597d",
        json!({"channel": login}),
    )
}

pub fn claim_drop(claim_id: &str) -> Value {
    persisted(
        "DropsPage_ClaimDropRewards",
        "a455deea71bdc9015b78eb49f4acfbce8baa7ccbedd28e549bb025bd0f751930",
        json!({"input": {"dropInstanceID": claim_id}}),
    )
}

/// Campaigns that are in progress, and all rewards received so far.
pub fn inventory() -> Value {
    persisted(
        "Inventory",
        "8337eb8541b314040b0edde0c09c5c7a2783ba1960aa9edfbf3bac16d0fec404",
        json!({"fetchRewardCampaigns": false}),
    )
}

/// All available campaigns, without their details.
pub fn campaigns() -> Value {
    persisted(
        "ViewerDropsDashboard",
        "c16bb890cc8ce7647a96ee69cd313d423a378a3dedadf630a1017cde18975feb",
        json!({"fetchRewardCampaigns": false}),
    )
}

pub fn campaign_details(user_id: u64, campaign_id: &str) -> Value {
    persisted(
        "DropCampaignDetails",
        "039277bf98f3130929262cc7c6efd9c141ca3749cb6dca442fc8ead9a53f77c1",
        json!({"channelLogin": user_id.to_string(), "dropID": campaign_id}),
    )
}

/// Progress of the drop that's currently being earned on a channel.
pub fn current_drop(channel_id: u64) -> Value {
    persisted(
        "DropCurrentSessionContext",
        "4d06b702d25d652afb9ef835d2a550031f1cf762b193523a92166f40ea3d142b",
        json!({"channelID": channel_id.to_string(), "channelLogin": ""}),
    )
}

/// Campaigns that can be progressed on a channel.
pub fn available_drops(channel_id: u64) -> Value {
    persisted(
        "DropsHighlightService_AvailableDrops",
        "782dad0f032942260171d2d80a654f88bdd0c5a9dddc392e9bc92218a0f42d20",
        json!({"channelID": channel_id.to_string()}),
    )
}

pub fn playback_token(login: &str) -> Value {
    persisted(
        "PlaybackAccessToken",
        "ed230aa1e33e07eebb8928504583da78a5173989fadfb1ac94be06a04f3cdbe9",
        json!({
            "isLive": true, "isVod": false, "login": login,
            "platform": "web", "playerType": "site", "vodID": "",
        }),
    )
}

/// Live channels streaming a game with drops enabled.
pub fn game_directory(slug: &str, limit: u32) -> Value {
    persisted(
        "DirectoryPage_Game",
        "86bcceb4e8b1a51256ff8eed8bd8aae4acacf80d737efe904f84f3aeadf8cafd",
        json!({
            "limit": limit, "slug": slug, "imageWidth": 50, "includeCostreaming": false,
            "options": {
                "broadcasterLanguages": [], "freeformTags": null,
                "includeRestricted": ["SUB_ONLY_LIVE"],
                "recommendationsContext": {"platform": "web"},
                "sort": "RELEVANCE", "systemFilters": ["DROPS_ENABLED"], "tags": [],
                "requestID": "JIRA-VXP-2397",
            },
            "sortTypeIsRecency": false,
        }),
    )
}

pub fn delete_notification(id: &str) -> Value {
    persisted(
        "OnsiteNotifications_DeleteNotification",
        "13d463c831f28ffe17dccf55b3148ed8b3edbbd0ebadd56352f1ff0160616816",
        json!({"input": {"id": id}}),
    )
}
