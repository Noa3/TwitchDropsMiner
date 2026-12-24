//! The user interface. It only shows what the miner reports, and sends commands to it.

mod dashboard;
mod drops;
mod help;
#[cfg(test)]
mod preview;
mod settings;
mod theme;
mod widgets;

use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::{Local, Utc};
use iced::alignment::Vertical;
use iced::widget::{button, column, container, image, operation, row, scrollable, space, text};
use iced::{Element, Fill, Padding, Point, Size, Subscription, Task, window};
use tokio::sync::mpsc::{UnboundedReceiver, UnboundedSender, unbounded_channel};

use self::theme::{SEMIBOLD, Tone};
use self::widgets::{Icon, icon, label, line, title};
use crate::api::Endpoints;
use crate::events::{ChannelRow, Command, Event, Events, Login, Mood};
use crate::i18n::{self, t, tf};
use crate::images::{Images, Picture};
use crate::miner;
use crate::model::{BOX_ART_SIZE, Campaign, TimedDrop};
use crate::planner::PriorityMode;
use crate::platform::{self, Tray, TrayAction};
use crate::storage::Settings;
use crate::updates::{self, Release};

const LOG_LINES: usize = 300;
const FOCUS_DELAY: Duration = Duration::from_millis(250);
const MIN_SIZE: Size = Size::new(900.0, 600.0);
const DEFAULT_SIZE: Size = Size::new(1120.0, 760.0);
const REWARD_SIZE: (u32, u32) = (224, 224);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Dashboard,
    Drops,
    Settings,
    Help,
}

/// Groups of campaigns, of which one is shown at a time. A campaign can be in several of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Filter {
    /// Everything that's going to be mined, or could be after linking the account.
    Mine,
    NotLinked,
    Upcoming,
    Finished,
    Excluded,
    Expired,
    All,
}

impl Filter {
    const ALL: [Self; 7] = [
        Self::Mine,
        Self::NotLinked,
        Self::Upcoming,
        Self::Finished,
        Self::Excluded,
        Self::Expired,
        Self::All,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Mine => "gui/inventory/filter/mine",
            Self::NotLinked => "gui/inventory/filter/not_linked",
            Self::Upcoming => "gui/inventory/filter/upcoming",
            Self::Finished => "gui/inventory/filter/finished",
            Self::Excluded => "gui/inventory/filter/excluded",
            Self::Expired => "gui/inventory/filter/expired",
            Self::All => "gui/inventory/filter/all",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum List {
    Priority,
    Exclude,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Move {
    Top,
    Up,
    Down,
}

#[derive(Debug, Clone)]
pub enum Change {
    Language(String),
    DarkMode(bool),
    Autostart(bool),
    AutostartTray(bool),
    CloseToTray(bool),
    Notifications(bool),
    CampaignNotifications(bool),
    CheckUpdates(bool),
    MineUnlinked(bool),
    PriorityMode(PriorityMode),
    Badges(bool),
    AvailableDrops(bool),
    ConnectionQuality(u8),
}

#[derive(Debug, Clone)]
pub enum Message {
    Miner(Event),
    Tray(TrayAction),
    /// Updates the remaining time.
    Second,
    Opened(window::Id),
    Window(window::Id, window::Event),
    /// Hide the window if there's a tray icon to open it again, or minimize it otherwise.
    Hide,
    HideOrMinimize {
        has_tray: bool,
    },
    ShowUnlessFocused,
    /// The window was supposed to stay hidden, but there's no tray icon.
    TrayMissing,
    Page(Page),
    Open(String),
    OpenFolder,
    Command(Command),
    Address(String),
    SubmitAddress,
    Search(String),
    Filter(Filter),
    ShowMore,
    Change(Change),
    Proxy(String),
    SubmitProxy,
    GameInput(List, String),
    AddGame(List, String),
    RemoveGame(List, String),
    MoveGame(usize, Move),
    Image(String, Option<Picture>),
    CheckForUpdate,
    Update(Option<Release>),
}

pub struct App {
    dir: PathBuf,
    settings: Settings,
    commands: UnboundedSender<Command>,
    window: Option<window::Id>,
    focused: bool,
    tray: Option<Tray>,
    tray_actions: Option<UnboundedSender<TrayAction>>,
    autostart: bool,
    page: Page,

    login: Login,
    mood: Mood,
    status: String,
    sockets: (usize, usize),
    log: VecDeque<(String, String)>,
    campaigns: Vec<Campaign>,
    channels: Vec<ChannelRow>,
    watching: Option<u64>,
    /// IDs of the campaign and the drop that's being earned.
    progress: Option<(String, String)>,
    progress_at: Instant,

    /// A newer version that's available.
    update: Option<Release>,

    loader: Images,
    images: HashMap<String, image::Handle>,
    requested_images: HashSet<String>,

    address: String,
    proxy: String,
    search: String,
    filter: Filter,
    shown_campaigns: usize,
    game_inputs: [String; 2],
}

/// Some texts contain symbols or colons at the end, which don't fit into this design.
fn label_of(key: &str) -> String {
    t(key).trim_end_matches(|c: char| !c.is_alphanumeric() && c != ')').to_owned()
}

pub fn run(dir: PathBuf, settings: Settings, start_in_tray: bool) -> iced::Result {
    let (events_sender, events) = unbounded_channel();
    let (commands, commands_receiver) = unbounded_channel();
    let (tray_sender, tray_receiver) = unbounded_channel();
    let setup = miner::Setup {
        dir: dir.clone(),
        settings: settings.clone(),
        endpoints: Endpoints::default(),
        events: Events(events_sender),
        commands: commands_receiver,
    };
    platform::update_autostart(settings.autostart_tray);
    if let Err(error) = platform::answer_other_instances(&dir, tray_sender.clone()) {
        log::warn!("Starting the application again won't show the window: {error}");
    }
    let mut app = App::new(dir, settings, commands);
    app.tray_actions = Some(tray_sender);
    let tasks = Task::batch([
        Task::future(miner::run(setup)).discard(),
        Task::run(stream(events), Message::Miner),
        Task::run(stream(tray_receiver), Message::Tray),
        Task::done(Message::CheckForUpdate),
        if start_in_tray {
            Task::perform(wait_for_tray(), |found| found)
                .then(|found| if found { Task::none() } else { Task::done(Message::TrayMissing) })
        } else {
            app.open_window()
        },
    ]);
    let start = Mutex::new(Some((app, tasks)));
    iced::daemon(
        move || start.lock().unwrap().take().expect("only started once"),
        App::update,
        App::view,
    )
    .title(|app: &App, _| app.title())
    .theme(|app: &App, _| theme::theme(app.settings.dark_mode))
    .subscription(App::subscription)
    .settings(iced::Settings {
        id: Some("twitch-drops-miner".into()),
        fonts: vec![
            include_bytes!("../../assets/fonts/Inter-Regular.ttf").into(),
            include_bytes!("../../assets/fonts/Inter-SemiBold.ttf").into(),
        ],
        default_font: theme::REGULAR,
        antialiasing: true,
        ..iced::Settings::default()
    })
    .run()
}

async fn shows_tray_icons() -> bool {
    tokio::task::spawn_blocking(platform::shows_tray_icons).await.unwrap_or(false)
}

/// The application may be started before the desktop is ready.
async fn wait_for_tray() -> bool {
    for _ in 0..15 {
        if shows_tray_icons().await {
            return true;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    false
}

fn stream<T: Send + 'static>(
    receiver: UnboundedReceiver<T>,
) -> impl iced::futures::Stream<Item = T> {
    iced::futures::stream::unfold(receiver, async |mut receiver| {
        Some((receiver.recv().await?, receiver))
    })
}

impl App {
    fn new(dir: PathBuf, settings: Settings, commands: UnboundedSender<Command>) -> Self {
        Self {
            loader: Images::new(&dir, &settings.proxy),
            proxy: settings.proxy.clone(),
            autostart: platform::is_autostart_enabled(),
            dir,
            settings,
            commands,
            window: None,
            focused: false,
            tray: None,
            tray_actions: None,
            page: Page::Dashboard,
            login: Login::LoggedOut,
            mood: Mood::Starting,
            status: String::new(),
            sockets: (0, 0),
            log: VecDeque::new(),
            campaigns: Vec::new(),
            channels: Vec::new(),
            watching: None,
            progress: None,
            progress_at: Instant::now(),
            update: None,
            images: HashMap::new(),
            requested_images: HashSet::new(),
            address: String::new(),
            search: String::new(),
            filter: Filter::Mine,
            shown_campaigns: drops::PAGE_SIZE,
            game_inputs: Default::default(),
        }
    }

    fn title(&self) -> String {
        match self.current_drop() {
            Some((campaign, drop)) => {
                let percent = drop.progress() * 100.0;
                format!("{percent:.0}% {} - Twitch Drops Miner", campaign.game.name)
            }
            None => "Twitch Drops Miner".to_owned(),
        }
    }

    // ---- information for the pages

    fn is_logged_in(&self) -> bool {
        matches!(self.login, Login::LoggedIn(_))
    }

    fn has_tray(&self) -> bool {
        // the screenshots show it as well
        self.tray.is_some() || cfg!(test)
    }

    fn current_drop(&self) -> Option<(&Campaign, &TimedDrop)> {
        let (campaign, drop) = self.progress.as_ref()?;
        let campaign = self.campaigns.iter().find(|c| c.id == *campaign)?;
        Some((campaign, campaign.drop(drop)?))
    }

    /// Counts down the current minute. Afterwards, the time stops until the next report.
    fn remaining_seconds(&self, minutes: i64) -> i64 {
        let passed = self.progress_at.elapsed().as_secs().min(60) as i64;
        (minutes * 60 - passed).max(0)
    }

    fn matches_search(&self, campaign: &Campaign) -> bool {
        let search = self.search.trim().to_lowercase();
        if search.is_empty() {
            // nothing can be earned by watching, only with a subscription
            return campaign.required_minutes() > 0;
        }
        [&campaign.game.name, &campaign.name].iter().any(|n| n.to_lowercase().contains(&search))
    }

    fn matches_filter(&self, campaign: &Campaign, filter: Filter) -> bool {
        let now = Utc::now();
        let game = &campaign.game.name;
        let (priority, exclude) = (&self.settings.priority, &self.settings.exclude);
        let is_listed = !self.settings.priority_mode.is_list_only()
            || priority.is_empty()
            || priority.contains(game);
        let is_open = !campaign.expired(now) && !campaign.finished();
        match filter {
            Filter::Mine => {
                let is_wanted = campaign.linked || priority.contains(game);
                is_open && is_wanted && is_listed && !exclude.contains(game)
            }
            Filter::NotLinked => is_open && !campaign.linked,
            Filter::Upcoming => campaign.upcoming(now),
            Filter::Finished => campaign.finished(),
            Filter::Excluded => exclude.contains(game) || campaign.linked && !is_listed,
            Filter::Expired => campaign.expired(now),
            Filter::All => true,
        }
    }

    fn visible_campaigns(&self) -> impl Iterator<Item = &Campaign> {
        let campaigns = self.campaigns.iter().filter(|c| self.matches_search(c));
        campaigns.filter(|c| self.matches_filter(c, self.filter))
    }

    fn game_input(&self, list: List) -> &str {
        &self.game_inputs[list as usize]
    }

    /// Games that could be added to a list, taking into account what was typed so far.
    fn suggestions(&self, list: List) -> Vec<String> {
        let search = self.game_input(list).trim().to_lowercase();
        if search.is_empty() && (list == List::Exclude || !self.settings.priority.is_empty()) {
            return Vec::new();
        }
        let mut names: BTreeSet<(bool, bool, &String)> = BTreeSet::new();
        for campaign in &self.campaigns {
            let name = &campaign.game.name;
            let is_listed = self.settings.priority.contains(name) && list == List::Priority
                || self.settings.exclude.contains(name) && list == List::Exclude;
            let lower = name.to_lowercase();
            if !is_listed && lower.contains(&search) {
                names.insert((!lower.starts_with(&search), !campaign.linked, name));
            }
        }
        let mut result: Vec<String> = Vec::new();
        for (_, _, name) in names {
            if !result.contains(name) {
                result.push(name.clone());
            }
        }
        result.truncate(8);
        result
    }

    /// The exact name of a game that was typed in a different case.
    fn best_match(&self, list: List) -> Option<String> {
        let search = self.game_input(list).trim().to_lowercase();
        self.campaigns.iter().map(|c| &c.game.name).find(|n| n.to_lowercase() == search).cloned()
    }

    fn is_proxy_valid(&self) -> bool {
        let proxy = self.proxy.trim();
        proxy.is_empty()
            || reqwest::Url::parse(proxy).is_ok_and(|url| {
                url.scheme() == "http" && url.has_host() && url.port_or_known_default().is_some()
            })
    }

    // ---- changes

    fn update(&mut self, message: Message) -> Task<Message> {
        if let Some(actions) = self.tray_actions.take() {
            // on macOS, this isn't possible before the application is fully started
            self.tray = Tray::new(actions);
        }
        match message {
            Message::Miner(event) => return self.handle_event(event),
            Message::Tray(TrayAction::Show) => return self.show_window(),
            Message::Tray(TrayAction::Quit) => return self.exit(),
            Message::Second => {}
            Message::Opened(id) => return window::gain_focus(id),
            Message::Window(id, event) if self.window == Some(id) => match event {
                window::Event::CloseRequested if self.settings.close_to_tray => return self.hide(),
                window::Event::CloseRequested => return self.exit(),
                window::Event::Focused => self.focused = true,
                window::Event::Unfocused => self.focused = false,
                window::Event::Resized(size) => {
                    self.settings.window_size = Some((size.width, size.height));
                }
                window::Event::Moved(position) => {
                    self.settings.window_position = Some((position.x, position.y));
                }
                _ => {}
            },
            Message::Window(..) => {}
            Message::Hide => return self.hide(),
            Message::HideOrMinimize { has_tray } => {
                let Some(id) = self.window else { return Task::none() };
                if !has_tray {
                    return window::minimize(id, true);
                }
                self.window = None;
                self.save();
                log::info!("The window was hidden");
                return window::close(id);
            }
            Message::ShowUnlessFocused if !self.focused => return self.show_window(),
            Message::ShowUnlessFocused => {}
            Message::TrayMissing if self.window.is_none() => return self.show_window(),
            Message::TrayMissing => {}
            Message::Page(page) => {
                self.page = page;
                return self.show_from_top();
            }
            Message::Open(url) => {
                if let Err(error) = open::that_detached(&url) {
                    log::error!("Failed to open {url}: {error}");
                }
            }
            Message::OpenFolder => {
                let _ = open::that_detached(&self.dir);
            }
            Message::Command(command) => self.send(command),
            Message::Address(address) => self.address = address,
            Message::SubmitAddress => {
                let address = std::mem::take(&mut self.address);
                self.send(Command::LoginAddress(address));
            }
            Message::Search(search) => {
                if self.search.is_empty() {
                    // somebody who's looking for a campaign wants to find it no matter where
                    self.filter = Filter::All;
                } else if search.is_empty() {
                    self.filter = Filter::Mine;
                }
                self.search = search;
                return self.show_from_top();
            }
            Message::Filter(filter) => {
                self.filter = filter;
                return self.show_from_top();
            }
            Message::ShowMore => {
                self.shown_campaigns += drops::PAGE_SIZE;
                return self.load_images();
            }
            Message::Change(change) => self.change(change),
            Message::Proxy(proxy) => self.proxy = proxy,
            Message::SubmitProxy => {
                if self.is_proxy_valid() {
                    self.proxy = self.proxy.trim().to_owned();
                    self.settings.proxy = self.proxy.clone();
                    self.loader = Images::new(&self.dir, &self.proxy);
                    self.apply_settings();
                }
            }
            Message::GameInput(list, value) => self.game_inputs[list as usize] = value,
            Message::AddGame(list, name) => {
                self.game_inputs[list as usize].clear();
                self.settings.priority.retain(|other| *other != name);
                self.settings.exclude.remove(&name);
                match list {
                    List::Priority => self.settings.priority.push(name),
                    List::Exclude => drop(self.settings.exclude.insert(name)),
                }
                self.apply_settings();
            }
            Message::RemoveGame(list, name) => {
                match list {
                    List::Priority => self.settings.priority.retain(|other| *other != name),
                    List::Exclude => drop(self.settings.exclude.remove(&name)),
                }
                self.apply_settings();
            }
            Message::MoveGame(index, to) => {
                let games = &mut self.settings.priority;
                let target = match to {
                    Move::Top => 0,
                    Move::Up => index.saturating_sub(1),
                    Move::Down => (index + 1).min(games.len().saturating_sub(1)),
                };
                if index < games.len() {
                    let game = games.remove(index);
                    games.insert(target, game);
                    self.apply_settings();
                }
            }
            Message::Image(url, Some(picture)) => {
                let handle =
                    image::Handle::from_rgba(picture.width, picture.height, picture.pixels);
                self.images.insert(url, handle);
            }
            Message::CheckForUpdate if self.settings.check_updates => {
                let check = updates::newer_release(self.loader.client());
                return Task::perform(check, Message::Update);
            }
            Message::CheckForUpdate => {}
            Message::Update(Some(release)) if self.update.as_ref() != Some(&release) => {
                let title = tf("gui/update/available", &[("version", &release.version)]);
                self.add_log(&title);
                platform::notify(&title, &t("gui/update/hint"));
                self.update = Some(release);
            }
            Message::Update(_) => {}
            // try again the next time it's needed
            Message::Image(url, None) => drop(self.requested_images.remove(&url)),
        }
        Task::none()
    }

    fn change(&mut self, change: Change) {
        let settings = &mut self.settings;
        match change {
            Change::Language(language) => {
                i18n::set_language(&language);
                settings.language = language;
                if let Some(tray) = &self.tray {
                    tray.translate();
                }
            }
            Change::DarkMode(value) => settings.dark_mode = value,
            Change::Autostart(value) => {
                platform::set_autostart(value, settings.autostart_tray);
                self.autostart = platform::is_autostart_enabled();
            }
            Change::AutostartTray(value) => {
                settings.autostart_tray = value;
                if self.autostart {
                    platform::set_autostart(true, value);
                }
            }
            Change::CloseToTray(value) => settings.close_to_tray = value,
            Change::Notifications(value) => settings.tray_notifications = value,
            Change::CampaignNotifications(value) => settings.campaign_notifications = value,
            Change::CheckUpdates(value) => {
                settings.check_updates = value;
                if !value {
                    self.update = None;
                }
            }
            Change::MineUnlinked(value) => settings.mine_unlinked = value,
            Change::PriorityMode(value) => settings.priority_mode = value,
            Change::Badges(value) => settings.enable_badges_emotes = value,
            Change::AvailableDrops(value) => settings.available_drops_check = value,
            Change::ConnectionQuality(value) => settings.connection_quality = value,
        }
        self.apply_settings();
    }

    fn send(&self, command: Command) {
        let _ = self.commands.send(command);
    }

    /// The miner also stores the settings.
    fn apply_settings(&self) {
        self.send(Command::Settings(Box::new(self.settings.clone())));
    }

    fn save(&self) {
        if let Err(error) = self.settings.save(&self.dir) {
            log::error!("Failed to save the settings: {error}");
        }
    }

    fn handle_event(&mut self, event: Event) -> Task<Message> {
        match event {
            Event::Log(message) => self.add_log(&message),
            Event::Status(status) => self.status = status,
            Event::Mood(mood) => {
                self.mood = mood;
                self.update_tray();
            }
            Event::Login(login) => {
                let needs_attention = login == Login::Required && self.login != login;
                self.login = login;
                if needs_attention {
                    self.page = Page::Dashboard;
                    return self.show_window();
                }
            }
            Event::Sockets { connected, topics } => self.sockets = (connected, topics),
            Event::Inventory(campaigns) => {
                self.campaigns = campaigns;
                return self.load_images();
            }
            Event::Campaign(campaign) => {
                if let Some(known) = self.campaigns.iter_mut().find(|c| c.id == campaign.id) {
                    *known = *campaign;
                    self.progress_at = Instant::now();
                }
                self.update_tray();
            }
            Event::Progress(progress) => {
                if self.progress != progress {
                    self.progress = progress;
                    self.progress_at = Instant::now();
                    self.update_tray();
                    return self.load_images();
                }
            }
            Event::Channels(channels) => self.channels = channels,
            Event::Channel(channel) => {
                if let Some(known) = self.channels.iter_mut().find(|c| c.id == channel.id) {
                    *known = channel;
                }
            }
            Event::Watching(watching) => self.watching = watching,
            Event::Claimed { game, reward } => {
                if self.settings.tray_notifications {
                    let title = t("gui/tray/notification_title");
                    platform::notify(&title, &format!("{game}\n{reward}"));
                }
            }
            Event::NewCampaigns(names) => {
                if self.settings.campaign_notifications {
                    platform::notify(&t("gui/tray/new_campaigns"), &names.join("\n"));
                }
            }
        }
        Task::none()
    }

    fn add_log(&mut self, message: &str) {
        let time = Local::now().format("%H:%M:%S").to_string();
        self.log.push_back((time, message.trim().to_owned()));
        if self.log.len() > LOG_LINES {
            self.log.pop_front();
        }
    }

    fn update_tray(&mut self) {
        let tooltip = match self.current_drop() {
            Some((campaign, drop)) => format!(
                "{}\n{} {:.0}%",
                campaign.game.name,
                drop.rewards_text().chars().take(60).collect::<String>(),
                drop.progress() * 100.0
            ),
            None => "Twitch Drops Miner".to_owned(),
        };
        if let Some(tray) = &mut self.tray {
            tray.update(self.mood, &tooltip);
        }
    }

    /// Without this, a page would keep the position of what was there before.
    fn show_from_top(&mut self) -> Task<Message> {
        self.shown_campaigns = drops::PAGE_SIZE;
        let top = scrollable::RelativeOffset::START;
        Task::batch([operation::snap_to(widgets::PAGE, top), self.load_images()])
    }

    /// Requests all images that are visible right now.
    fn load_images(&mut self) -> Task<Message> {
        let mut wanted: Vec<(String, (u32, u32))> = Vec::new();
        let mut add = |campaign: &Campaign| {
            wanted.push((campaign.image_url.clone(), BOX_ART_SIZE));
            let rewards = campaign.drops.iter().filter_map(|drop| drop.benefits.first());
            wanted.extend(rewards.map(|reward| (reward.image_url.clone(), REWARD_SIZE)));
        };
        if let Some((campaign, _)) = self.current_drop() {
            add(campaign);
        }
        if self.page == Page::Drops && self.window.is_some() {
            self.visible_campaigns().take(self.shown_campaigns).for_each(add);
        }
        wanted.retain(|(url, _)| !url.is_empty() && self.requested_images.insert(url.clone()));
        Task::batch(wanted.into_iter().map(|(url, size)| {
            let load = self.loader.clone().load(url.clone(), size);
            Task::perform(load, move |picture| Message::Image(url.clone(), picture))
        }))
    }

    // ---- window

    fn open_window(&mut self) -> Task<Message> {
        let size = self.settings.window_size.map_or(DEFAULT_SIZE, |(width, height)| {
            Size::new(width.max(MIN_SIZE.width), height.max(MIN_SIZE.height))
        });
        let position = match self.settings.window_position {
            // minimized windows report positions far outside of the screen on Windows
            Some((x, y)) if x > -10_000.0 && y > -10_000.0 => {
                window::Position::Specific(Point::new(x, y))
            }
            _ => window::Position::Centered,
        };
        let icon = platform::load_icon(include_bytes!("../../icons/pickaxe.ico")).and_then(
            |(pixels, width, height)| window::icon::from_rgba(pixels, width, height).ok(),
        );
        let (id, task) = window::open(window::Settings {
            size,
            position,
            icon,
            min_size: Some(MIN_SIZE),
            exit_on_close_request: false,
            #[cfg(target_os = "linux")]
            platform_specific: window::settings::PlatformSpecific {
                application_id: "twitch-drops-miner".into(),
                ..Default::default()
            },
            ..window::Settings::default()
        });
        self.window = Some(id);
        self.focused = false;
        log::info!("The window was opened");
        task.map(Message::Opened)
    }

    fn hide(&self) -> Task<Message> {
        if self.tray.is_none() {
            return Task::done(Message::HideOrMinimize { has_tray: false });
        }
        // this can change while running, so check it right before it matters
        Task::perform(shows_tray_icons(), |has_tray| Message::HideOrMinimize { has_tray })
    }

    fn show_window(&mut self) -> Task<Message> {
        match self.window {
            Some(id) if platform::can_raise_windows() => {
                Task::batch([window::minimize(id, false), window::gain_focus(id)])
            }
            // it may have been minimized just now, without the application knowing about it yet
            Some(_) if self.focused => {
                Task::perform(tokio::time::sleep(FOCUS_DELAY), |()| Message::ShowUnlessFocused)
            }
            // only a new window appears in front of the others
            Some(id) => self.open_window().chain(window::close(id)),
            None => Task::batch([self.open_window(), self.load_images()]),
        }
    }

    fn exit(&mut self) -> Task<Message> {
        self.save();
        iced::exit()
    }

    fn subscription(&self) -> Subscription<Message> {
        let mut subscriptions =
            vec![window::events().map(|(id, event)| Message::Window(id, event))];
        subscriptions.push(iced::time::every(updates::INTERVAL).map(|_| Message::CheckForUpdate));
        // no need to do anything while nobody is looking
        if self.window.is_some() && self.progress.is_some() && self.page == Page::Dashboard {
            subscriptions.push(iced::time::every(Duration::from_secs(1)).map(|_| Message::Second));
        }
        Subscription::batch(subscriptions)
    }

    fn view(&self, _window: window::Id) -> Element<'_, Message> {
        self.content()
    }

    fn content(&self) -> Element<'_, Message> {
        let page = match self.page {
            Page::Dashboard => dashboard::view(self),
            Page::Drops => drops::view(self),
            Page::Settings => settings::view(self),
            Page::Help => help::view(self),
        };
        let page = container(page).width(Fill).height(Fill).style(theme::page);
        row![self.sidebar(), page].into()
    }

    fn sidebar(&self) -> Element<'_, Message> {
        let link = |page: Page, symbol: Icon, key: &str| {
            let selected = self.page == page;
            let tone = if selected { Tone::Accent } else { Tone::Muted };
            let content = row![icon(symbol, 18, tone), text(t(key)).size(14).font(SEMIBOLD)];
            button(content.spacing(12).align_y(Vertical::Center))
                .padding(Padding::from([10, 12]))
                .width(Fill)
                .style(theme::selectable(selected))
                .on_press(Message::Page(page))
        };
        let info = |symbol: Icon, tone: Tone, content: String| {
            row![icon(symbol, 14, tone), line(label(content, 12, Tone::Muted))]
                .spacing(8)
                .align_y(Vertical::Center)
        };
        let (connected, topics) = self.sockets;
        let connection = if connected > 0 {
            let values = [("count", connected.to_string()), ("topics", topics.to_string())];
            let values = values.each_ref().map(|(name, value)| (*name, value.as_str()));
            info(Icon::Wifi, Tone::Success, tf("gui/websocket/summary", &values))
        } else {
            info(Icon::Offline, Tone::Muted, t("gui/websocket/disconnected"))
        };
        let account = match self.login {
            Login::LoggedIn(id) => {
                info(Icon::User, Tone::Success, format!("{} ({id})", t("gui/login/logged_in")))
            }
            _ => info(Icon::User, Tone::Muted, t("gui/login/logged_out")),
        };
        let logo = image(LOGO.clone()).width(26).height(26);
        let mut content = column![
            row![logo, title("Drops Miner", 17)].spacing(10).align_y(Vertical::Center).padding(10),
            space().height(8),
            link(Page::Dashboard, Icon::Dashboard, "gui/tabs/main"),
            link(Page::Drops, Icon::Drops, "gui/tabs/inventory"),
            link(Page::Settings, Icon::Settings, "gui/tabs/settings"),
            link(Page::Help, Icon::Help, "gui/tabs/help"),
            space().height(Fill),
            column![connection, account].spacing(8).padding(10),
        ]
        .spacing(4);
        if let Some(release) = &self.update {
            let text = tf("gui/update/available", &[("version", &release.version)]);
            let button = button(iced::widget::text(text).size(13).font(SEMIBOLD))
                .padding(Padding::from([9, 10]))
                .width(Fill);
            let button = button.style(theme::primary).on_press(Message::Open(release.url.clone()));
            content = content.push(button);
        }
        if self.has_tray() {
            let text = text(t("gui/tray/minimize")).size(13).wrapping(text::Wrapping::None);
            let hide = row![icon(Icon::Tray, 14, Tone::Muted), container(text).clip(true)];
            content = content.push(
                button(hide.spacing(8).align_y(Vertical::Center))
                    .padding(Padding::from([9, 10]))
                    .width(Fill)
                    .style(theme::secondary)
                    .on_press(Message::Hide),
            );
        }
        container(content).padding(12).width(220).height(Fill).style(theme::sidebar).into()
    }
}

static LOGO: std::sync::LazyLock<image::Handle> = std::sync::LazyLock::new(|| {
    let (pixels, width, height) =
        platform::load_icon(include_bytes!("../../icons/pickaxe.ico")).expect("built-in image");
    image::Handle::from_rgba(width, height, pixels)
});
