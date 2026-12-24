//! Messages exchanged between the miner and the user interface.

use tokio::sync::mpsc::UnboundedSender;

use crate::model::{Campaign, Game};
use crate::storage::Settings;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    LoggedOut,
    /// The user has to start the login.
    Required,
    /// The browser is open, waiting for the user to finish.
    InBrowser,
    /// There's no usable browser, the address has to be pasted by the user.
    NeedsAddress,
    LoggedIn(u64),
}

/// The overall state, which is also what the tray icon shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Starting,
    Working,
    Idle,
    Mining,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelRow {
    pub id: u64,
    pub name: String,
    pub login: String,
    pub game: Option<Game>,
    pub viewers: Option<u64>,
    pub online: bool,
    /// The channel is expected to go online shortly.
    pub pending: bool,
    pub drops_enabled: bool,
    pub acl_based: bool,
}

#[derive(Debug, Clone)]
pub enum Event {
    Log(String),
    Status(String),
    Mood(Mood),
    Login(Login),
    Sockets {
        connected: usize,
        topics: usize,
    },
    Inventory(Vec<Campaign>),
    Campaign(Box<Campaign>),
    /// The drop that's being earned, as (campaign ID, drop ID).
    Progress(Option<(String, String)>),
    Channels(Vec<ChannelRow>),
    Channel(ChannelRow),
    Watching(Option<u64>),
    /// Campaigns that weren't there the last time, for games that the user is interested in.
    NewCampaigns(Vec<String>),
    Claimed {
        game: String,
        reward: String,
    },
}

#[derive(Debug, Clone)]
pub enum Command {
    /// Log in using a separate browser window.
    Login,
    /// Log in using the default browser, and paste the address afterwards.
    LoginElsewhere,
    LoginAddress(String),
    Logout,
    Reload,
    Switch(u64),
    Settings(Box<Settings>),
}

/// Sends events to the user interface. Nothing happens if it's gone already.
#[derive(Debug, Clone)]
pub struct Events(pub UnboundedSender<Event>);

impl Events {
    pub fn send(&self, event: Event) {
        let _ = self.0.send(event);
    }

    pub fn log(&self, message: impl Into<String>) {
        let message = message.into();
        log::info!("{message}");
        self.send(Event::Log(message));
    }

    pub fn status(&self, status: impl Into<String>) {
        self.send(Event::Status(status.into()));
    }
}
