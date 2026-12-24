//! Logs in using a separate window of an installed browser.
//!
//! Twitch hands out the access token as a part of the address that it redirects to after the login.
//! Any Chromium-based browser tells the addresses of its tabs through its debugging port.

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use std::{env, io};

use futures_util::SinkExt;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::process::{Child, Command};
use tokio::time::{sleep, timeout};
use tokio_tungstenite::tungstenite::Message;

use crate::api::CLIENT_ID;

const STARTUP_TIME: Duration = Duration::from_secs(30);

pub fn login_url() -> String {
    format!(
        "https://www.twitch.tv/login?client_id={CLIENT_ID}&redirect_params=client_id%3D{CLIENT_ID}\
         %26redirect_uri%3Dhttps%253A%252F%252Fwww.twitch.tv%252F%26response_type%3Dtoken"
    )
}

/// Extracts the access token from the address of the page after logging in.
pub fn token_from_address(address: &str) -> Option<String> {
    let (_, rest) = address.split_once("#access_token=")?;
    let token: String = rest.chars().take_while(char::is_ascii_alphanumeric).collect();
    (!token.is_empty()).then_some(token)
}

fn candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    let names: &[&str] = if cfg!(windows) {
        &["chrome.exe", "msedge.exe", "brave.exe", "vivaldi.exe"]
    } else {
        &[
            "google-chrome-stable",
            "google-chrome",
            "chromium",
            "chromium-browser",
            "chrome",
            "brave-browser",
            "brave",
            "microsoft-edge-stable",
            "microsoft-edge",
            "vivaldi-stable",
            "vivaldi",
            "ungoogled-chromium",
        ]
    };
    for folder in env::split_paths(&env::var_os("PATH").unwrap_or_default()) {
        paths.extend(names.iter().map(|name| folder.join(name)));
    }
    if cfg!(windows) {
        for variable in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
            let Some(folder) = env::var_os(variable).map(PathBuf::from) else { continue };
            paths.extend([
                folder.join("Google/Chrome/Application/chrome.exe"),
                folder.join("Microsoft/Edge/Application/msedge.exe"),
                folder.join("BraveSoftware/Brave-Browser/Application/brave.exe"),
                folder.join("Vivaldi/Application/vivaldi.exe"),
                folder.join("Chromium/Application/chrome.exe"),
            ]);
        }
    } else if cfg!(target_os = "macos") {
        let folders = [
            Some(PathBuf::from("/Applications")),
            dirs::home_dir().map(|h| h.join("Applications")),
        ];
        for folder in folders.into_iter().flatten() {
            for name in ["Google Chrome", "Chromium", "Brave Browser", "Microsoft Edge", "Vivaldi"]
            {
                paths.push(folder.join(format!("{name}.app/Contents/MacOS/{name}")));
            }
        }
    } else {
        // these aren't a part of PATH on every distribution
        let user = dirs::data_dir().map(|dir| dir.join("flatpak/exports/bin"));
        for folder in user.into_iter().chain(["/var/lib/flatpak/exports/bin".into()]) {
            for id in [
                "com.google.Chrome",
                "org.chromium.Chromium",
                "com.brave.Browser",
                "com.microsoft.Edge",
                "com.vivaldi.Vivaldi",
            ] {
                paths.push(folder.join(id));
            }
        }
        paths.extend(["/snap/bin/chromium".into(), "/snap/bin/brave".into()]);
    }
    paths
}

pub fn find_browser() -> Option<PathBuf> {
    candidates().into_iter().find(|path| path.is_file())
}

pub struct Browser {
    process: Child,
    port: u16,
    client: reqwest::Client,
    // removes the profile when dropped
    _profile: tempfile::TempDir,
}

impl Browser {
    pub async fn open(path: &Path, url: &str, extra_arguments: &[&str]) -> io::Result<Self> {
        // let the system pick a free port
        let port = TcpListener::bind(("127.0.0.1", 0)).await?.local_addr()?.port();
        let profile = tempfile::Builder::new().prefix("tdm-login-").tempdir()?;
        let mut command = Command::new(path);
        command
            .arg(format!("--remote-debugging-port={port}"))
            .arg(format!("--user-data-dir={}", profile.path().display()))
            .args(["--no-first-run", "--no-default-browser-check", "--new-window"])
            .args(extra_arguments)
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        // the debugging port is local, a proxy must not be used for it
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(5)).build();
        let client = client.map_err(io::Error::other)?;
        Ok(Self { process: command.spawn()?, port, client, _profile: profile })
    }

    async fn query(&self, path: &str) -> Option<Value> {
        let url = format!("http://127.0.0.1:{}/json/{path}", self.port);
        self.client.get(url).send().await.ok()?.json().await.ok()
    }

    /// Waits for the login to be completed. Returns nothing if the browser was closed before.
    pub async fn wait_for_token(&mut self) -> Option<String> {
        let started = async {
            while self.query("version").await.is_none() {
                sleep(Duration::from_millis(250)).await;
            }
        };
        timeout(STARTUP_TIME, started).await.ok()?;
        loop {
            let tabs = self.query("list").await?;
            let tabs = tabs.as_array()?;
            if let Some(token) =
                tabs.iter().filter_map(|tab| tab["url"].as_str()).find_map(token_from_address)
            {
                return Some(token);
            }
            if !tabs.iter().any(|tab| tab["type"] == "page") {
                // on macOS, the browser keeps running after closing its last window
                return None;
            }
            sleep(Duration::from_millis(500)).await;
        }
    }

    /// Closes the browser window.
    pub async fn close(mut self) {
        let graceful = async {
            let version = self.query("version").await?;
            let url = version["webSocketDebuggerUrl"].as_str()?;
            let (mut socket, _) = tokio_tungstenite::connect_async(url).await.ok()?;
            let message = json!({"id": 1, "method": "Browser.close"}).to_string();
            socket.send(Message::text(message)).await.ok()?;
            self.process.wait().await.ok()
        };
        if !matches!(timeout(Duration::from_secs(5), graceful).await, Ok(Some(_))) {
            let _ = self.process.kill().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_token_in_addresses() {
        let address = "https://www.twitch.tv/#access_token=abc123XYZ&scope=&token_type=bearer";
        assert_eq!(token_from_address(address).as_deref(), Some("abc123XYZ"));
        assert_eq!(token_from_address("https://www.twitch.tv/"), None);
        assert_eq!(token_from_address("https://www.twitch.tv/#access_token="), None);
    }

    /// Needs an installed browser: cargo test -- --ignored browser
    #[tokio::test]
    #[ignore]
    async fn reads_the_token_from_a_real_browser() {
        crate::util::init_tls();
        let path = find_browser().expect("no browser found");
        let page = "data:text/html,<title>x</title>#access_token=abc123&scope=";
        let mut browser = Browser::open(&path, page, &["--headless=new"]).await.unwrap();
        assert_eq!(browser.wait_for_token().await.as_deref(), Some("abc123"));
        browser.close().await;
    }
}
