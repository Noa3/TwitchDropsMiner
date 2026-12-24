#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod browser;
mod channel;
mod events;
mod gql;
mod headless;
mod i18n;
mod images;
#[cfg(test)]
mod live_tests;
mod logger;
mod miner;
#[cfg(test)]
mod miner_tests;
mod model;
mod planner;
mod platform;
mod pubsub;
mod storage;
mod ui;
mod updates;
mod util;

use std::process::ExitCode;
use std::{env, fs};

const HELP: &str = "\
Usage: TwitchDropsMiner [OPTIONS]

  --tray             Start without a window, only showing the tray icon
  --headless         Run without any window or tray icon, for example on a server
  --data-dir <PATH>  Folder for the settings, the login and the cache
  -v, --verbose      Write more details into the log file
  --version          Show the version
  --help             Show this text
";

fn main() -> ExitCode {
    let (mut tray, mut headless, mut verbose) = (false, false, false);
    let mut data_dir = None;
    let mut arguments = env::args_os().skip(1);
    while let Some(argument) = arguments.next() {
        match argument.to_str() {
            Some("--tray") => tray = true,
            Some("--headless") => headless = true,
            Some("-v" | "-vv" | "-vvv" | "-vvvv" | "--verbose") => verbose = true,
            // the log file is always written, this is what the Python version required
            Some("--log") => {}
            Some("--data-dir") => data_dir = arguments.next().map(Into::into),
            Some("--version") => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                return ExitCode::SUCCESS;
            }
            Some("--help") => {
                print!("{HELP}");
                return ExitCode::SUCCESS;
            }
            _ => {
                eprint!("Unknown option: {}\n\n{HELP}", argument.display());
                return ExitCode::from(2);
            }
        }
    }
    let dir = data_dir.unwrap_or_else(storage::data_dir);
    if let Err(error) = fs::create_dir_all(&dir) {
        eprintln!("The folder {} can't be used: {error}", dir.display());
        return ExitCode::from(4);
    }
    let _lock = match platform::lock(&dir) {
        Ok(Some(lock)) => lock,
        Ok(None) => {
            if !headless && platform::show_other_instance(&dir) {
                return ExitCode::SUCCESS;
            }
            i18n::set_language(&storage::Settings::load(&dir).language);
            let message = i18n::t("error/already_running");
            eprintln!("{message}");
            if !headless {
                // most people don't start it from a console
                platform::notify("Twitch Drops Miner", &message).join().ok();
            }
            return ExitCode::from(3);
        }
        Err(error) => {
            eprintln!("The folder {} can't be used: {error}", dir.display());
            return ExitCode::from(4);
        }
    };
    logger::init(&dir, verbose);
    util::init_tls();
    let settings = storage::Settings::load(&dir);
    i18n::set_language(&settings.language);
    if headless {
        return headless::run(dir, settings);
    }
    match ui::run(dir, settings, tray) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            log::error!("The window can't be shown: {error}");
            eprintln!("The window can't be shown: {error}");
            ExitCode::FAILURE
        }
    }
}
