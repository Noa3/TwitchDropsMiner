//! Writes a log file, which helps to find out what went wrong.

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;

use log::{LevelFilter, Log, Metadata, Record};

const MAX_SIZE: u64 = 2 * 1024 * 1024;

struct Logger(Mutex<File>);

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        // the libraries log way too much
        metadata.target().starts_with(env!("CARGO_CRATE_NAME"))
            || metadata.level() <= log::Level::Error
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata())
            && let Ok(mut file) = self.0.lock()
        {
            let time = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
            let _ = writeln!(file, "{time} {:>5} {}", record.level(), record.args());
        }
    }

    fn flush(&self) {}
}

pub fn init(dir: &Path, verbose: bool) {
    let path = dir.join("log.txt");
    if fs::metadata(&path).is_ok_and(|file| file.len() > MAX_SIZE) {
        let _ = fs::rename(&path, dir.join("log.old.txt"));
    }
    if let Ok(file) = OpenOptions::new().create(true).append(true).open(path)
        && log::set_boxed_logger(Box::new(Logger(Mutex::new(file)))).is_ok()
    {
        log::set_max_level(if verbose { LevelFilter::Debug } else { LevelFilter::Info });
        log::info!("Version {} started", env!("CARGO_PKG_VERSION"));
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        log::error!("{info}");
        default_hook(info);
    }));
}
