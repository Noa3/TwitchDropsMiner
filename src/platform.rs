//! Integration into the desktop: tray icon, notifications, autostart.

use std::fs::{File, TryLockError};
use std::path::Path;
use std::sync::Arc;
use std::thread::JoinHandle;

use tokio::sync::mpsc::UnboundedSender;
use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::events::Mood;
use crate::i18n::t;

const APP_NAME: &str = "TwitchDropsMiner";

/// Makes sure that only one instance uses the files at the same time.
/// The returned file has to be kept open. Returns nothing if there's another instance.
pub fn lock(dir: &Path) -> std::io::Result<Option<File>> {
    let file = File::create(dir.join("lock.file"))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

pub fn notify(title: &str, text: &str) -> JoinHandle<()> {
    let mut notification = notify_rust::Notification::new();
    notification.appname("Twitch Drops Miner").summary(title).body(text);
    #[cfg(target_os = "linux")]
    notification.icon("twitch-drops-miner");
    // showing a notification can take a while on some systems
    std::thread::spawn(move || {
        if let Err(error) = notification.show() {
            log::warn!("Failed to show a notification: {error}");
        }
    })
}

fn auto_launch(tray: bool) -> Option<auto_launch::AutoLaunch> {
    let path = std::env::var("APPIMAGE")
        .ok()
        .or_else(|| Some(std::env::current_exe().ok()?.to_str()?.to_owned()))?;
    let arguments: &[&str] = if tray { &["--tray"] } else { &[] };
    auto_launch::AutoLaunchBuilder::new()
        .set_app_name(APP_NAME)
        .set_app_path(&path)
        .set_args(arguments)
        .set_windows_enable_mode(auto_launch::WindowsEnableMode::CurrentUser)
        .build()
        .inspect_err(|error| log::error!("Autostart isn't available: {error}"))
        .ok()
}

pub fn is_autostart_enabled() -> bool {
    auto_launch(false).is_some_and(|launch| launch.is_enabled().unwrap_or(false))
}

/// Points the autostart to this executable. It could have been moved in the meantime,
/// or the entry was created by the Python version.
pub fn update_autostart(tray: bool) {
    if !cfg!(debug_assertions) && is_autostart_enabled() {
        set_autostart(true, tray);
    }
}

pub fn set_autostart(enabled: bool, tray: bool) {
    let Some(launch) = auto_launch(tray) else {
        return;
    };
    #[cfg(target_os = "linux")]
    if let Some(dir) = dirs::config_dir() {
        // this folder doesn't exist by default on every distribution
        let _ = std::fs::create_dir_all(dir.join("autostart"));
    }
    #[cfg(target_os = "macos")]
    if let Some(dir) = dirs::home_dir() {
        let _ = std::fs::create_dir_all(dir.join("Library/LaunchAgents"));
    }
    let result = if enabled { launch.enable() } else { launch.disable() };
    if let Err(error) = result {
        log::error!("Failed to change the autostart: {error}");
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayAction {
    Show,
    Quit,
}

pub struct Tray {
    icon: TrayIcon,
    show: MenuItem,
    quit: MenuItem,
    mood: Mood,
}

pub fn load_icon(data: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let image = image::load_from_memory(data).ok()?.into_rgba8();
    let (width, height) = image.dimensions();
    Some((image.into_raw(), width, height))
}

fn tray_image(mood: Mood) -> Option<Icon> {
    let data: &[u8] = match mood {
        Mood::Starting => include_bytes!("../icons/pickaxe.ico"),
        Mood::Working => include_bytes!("../icons/maint.ico"),
        Mood::Idle => include_bytes!("../icons/idle.ico"),
        Mood::Mining => include_bytes!("../icons/active.ico"),
        Mood::Error => include_bytes!("../icons/error.ico"),
    };
    let (pixels, width, height) = load_icon(data)?;
    Icon::from_rgba(pixels, width, height).ok()
}

impl Tray {
    /// Has to be called on the main thread. Returns nothing if the desktop doesn't have a tray.
    pub fn new(actions: UnboundedSender<TrayAction>) -> Option<Self> {
        let show = MenuItem::with_id("show", t("gui/tray/show"), true, None);
        let quit = MenuItem::with_id("quit", t("gui/tray/quit"), true, None);
        let menu = Menu::with_items(&[&show, &quit]).ok()?;
        let sender = actions.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            let quit = event.id().as_ref() == "quit";
            let _ = sender.send(if quit { TrayAction::Quit } else { TrayAction::Show });
        })));
        TrayIconEvent::set_event_handler(Some(move |event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = actions.send(TrayAction::Show);
            }
        }));
        let mood = Mood::Starting;
        let mut icon = TrayIconBuilder::new().with_id(APP_NAME);
        if cfg!(target_os = "linux") {
            // macOS would show it next to the icon
            icon = icon.with_title("Twitch Drops Miner");
        }
        let icon = icon
            .with_tooltip("Twitch Drops Miner")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(false)
            .with_icon(tray_image(mood)?)
            .build()
            .inspect_err(|error| log::warn!("The tray icon isn't available: {error}"))
            .ok()?;
        Some(Self { icon, show, quit, mood })
    }

    pub fn update(&mut self, mood: Mood, tooltip: &str) {
        if self.mood != mood {
            self.mood = mood;
            let _ = self.icon.set_icon(tray_image(mood));
        }
        let _ = self.icon.set_tooltip(Some(tooltip));
    }

    pub fn translate(&self) {
        self.show.set_text(t("gui/tray/show"));
        self.quit.set_text(t("gui/tray/quit"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_instance_gets_the_lock() {
        let dir = tempfile::tempdir().unwrap();
        let first = lock(dir.path()).unwrap();
        assert!(first.is_some());
        assert!(lock(dir.path()).unwrap().is_none());
        drop(first);
        assert!(lock(dir.path()).unwrap().is_some());
    }

    #[test]
    fn all_tray_images_can_be_loaded() {
        for mood in [Mood::Starting, Mood::Working, Mood::Idle, Mood::Mining, Mood::Error] {
            assert!(tray_image(mood).is_some(), "{mood:?}");
        }
    }
}
