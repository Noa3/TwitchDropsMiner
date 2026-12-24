//! Runs without any window, for example on a server. Uses the same files as the normal version.

use std::io::{IsTerminal, Write};
use std::path::PathBuf;
use std::process::ExitCode;

use chrono::Local;
use tokio::io::{AsyncBufReadExt, BufReader, Lines, Stdin};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};

use crate::api::Endpoints;
use crate::browser;
use crate::events::{Command, Event, Events, Login};
use crate::miner;
use crate::model::Campaign;
use crate::storage::Settings;

/// Reports the progress every time that another part of this size is done.
const PROGRESS_STEP: i64 = 10;

#[derive(Default)]
struct Progress {
    campaigns: Vec<Campaign>,
    current: Option<(String, String)>,
    reported: Option<(String, i64)>,
}

impl Progress {
    /// Returns a line of text if there's something new to tell.
    fn update(&mut self) -> Option<String> {
        let (campaign_id, drop_id) = self.current.as_ref()?;
        let campaign = self.campaigns.iter().find(|c| c.id == *campaign_id)?;
        let drop = campaign.drop(drop_id)?;
        let percent = (drop.progress() * 100.0) as i64;
        let step = (drop_id.clone(), percent / PROGRESS_STEP);
        if self.reported.as_ref() == Some(&step) {
            return None;
        }
        self.reported = Some(step);
        let (minutes, required) = (drop.current_minutes(), drop.required_minutes);
        let name = drop.rewards_text();
        Some(format!("{}: {name} {percent}% ({minutes}/{required} min)", campaign.game.name))
    }
}

fn print(message: &str) {
    println!("{} {}", Local::now().format("%Y-%m-%d %H:%M:%S"), message.trim());
    let _ = std::io::stdout().flush();
}

pub fn run(dir: PathBuf, settings: Settings) -> ExitCode {
    let runtime = match tokio::runtime::Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("Failed to start: {error}");
            return ExitCode::FAILURE;
        }
    };
    let code = runtime.block_on(run_until_stopped(dir, settings, Endpoints::default()));
    // reading from the console can't be interrupted
    runtime.shutdown_background();
    code
}

async fn run_until_stopped(dir: PathBuf, settings: Settings, endpoints: Endpoints) -> ExitCode {
    let (events_sender, mut events) = unbounded_channel();
    let (commands, commands_receiver) = unbounded_channel();
    let setup = miner::Setup {
        dir: dir.clone(),
        settings,
        endpoints,
        events: Events(events_sender),
        commands: commands_receiver,
    };
    let miner = tokio::spawn(miner::run(setup));
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    let mut progress = Progress::default();
    let mut login_required = false;
    let stop = stop_requested();
    tokio::pin!(stop);
    loop {
        tokio::select! {
            () = &mut stop => break,
            event = events.recv() => match event {
                None => return ExitCode::FAILURE,
                Some(Event::Log(message)) => print(&message),
                Some(Event::Login(Login::Required)) => {
                    if !std::io::stdin().is_terminal() {
                        eprintln!(
                            "A login is required. Log in with the normal version, and copy its \
                             session.json into {}, or start this once in a terminal.",
                            dir.display()
                        );
                        return ExitCode::FAILURE;
                    }
                    login_required = true;
                    println!(
                        "\nOpen this page in any browser and log in:\n\n{}\n\n\
                         Then paste the address of the page that you end up on:",
                        browser::login_url()
                    );
                }
                Some(Event::Login(Login::LoggedIn(_))) => login_required = false,
                Some(Event::Inventory(campaigns)) => progress.campaigns = campaigns,
                Some(Event::Campaign(campaign)) => {
                    if let Some(known) = progress.campaigns.iter_mut().find(|c| c.id == campaign.id) {
                        *known = *campaign;
                    }
                }
                Some(Event::Progress(current)) => {
                    progress.current = current;
                    if let Some(text) = progress.update() {
                        print(&text);
                    }
                }
                Some(_) => {}
            },
            () = read_address(&mut input, &commands), if login_required => {}
        }
    }
    // the miner stops as soon as nobody sends commands anymore
    drop(commands);
    let _ = tokio::time::timeout(std::time::Duration::from_secs(5), miner).await;
    ExitCode::SUCCESS
}

async fn read_address(input: &mut Lines<BufReader<Stdin>>, commands: &UnboundedSender<Command>) {
    match input.next_line().await {
        Ok(Some(line)) if line.trim().is_empty() => {}
        Ok(Some(line)) => {
            let _ = commands.send(Command::LoginAddress(line.trim().to_owned()));
        }
        // the terminal is gone
        _ => std::future::pending().await,
    }
}

/// Without this, the process couldn't be stopped inside of a container.
async fn stop_requested() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! {
                _ = terminate.recv() => {}
                _ = tokio::signal::ctrl_c() => {}
            }
            return;
        }
    }
    let _ = tokio::signal::ctrl_c().await;
}
