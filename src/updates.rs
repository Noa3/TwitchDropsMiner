//! Looks for a newer version. It's only announced, nothing gets downloaded or installed.

use std::time::Duration;

use semver::Version;
use serde_json::Value;

pub const INTERVAL: Duration = Duration::from_secs(24 * 60 * 60);
const RELEASES: &str = "https://api.github.com/repos/Noa3/TwitchDropsMiner/releases?per_page=20";
const CURRENT: &str = env!("CARGO_PKG_VERSION");

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    pub url: String,
}

pub async fn newer_release(client: reqwest::Client) -> Option<Release> {
    find(client, CURRENT).await
}

/// Same as above, as if this was an ancient test version.
#[cfg(test)]
pub async fn newest_release(client: reqwest::Client) -> Option<Release> {
    find(client, "0.0.1-test").await
}

async fn find(client: reqwest::Client, current: &str) -> Option<Release> {
    let request = async {
        let request = client.get(RELEASES).header("User-Agent", "TwitchDropsMiner");
        request.send().await?.error_for_status()?.json::<Value>().await
    };
    match request.await {
        Ok(releases) => find_newer(&releases, current),
        Err(error) => {
            log::info!("Looking for a newer version failed: {error}");
            None
        }
    }
}

/// Test versions are only offered to those who are using one already.
fn find_newer(releases: &Value, current: &str) -> Option<Release> {
    let current = Version::parse(current).ok()?;
    let newer = releases.as_array()?.iter().filter_map(|release| {
        let version = Version::parse(release["tag_name"].as_str()?.trim_start_matches('v')).ok()?;
        let is_test = !version.pre.is_empty() || release["prerelease"].as_bool()?;
        let is_suitable = !release["draft"].as_bool()? && (!is_test || !current.pre.is_empty());
        let url = release["html_url"].as_str()?.to_owned();
        (is_suitable && version > current).then_some((version, url))
    });
    let (version, url) = newer.max_by(|(a, _), (b, _)| a.cmp(b))?;
    Some(Release { version: version.to_string(), url })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn finds_the_newest_suitable_release() {
        let release = |tag: &str, prerelease: bool, draft: bool| json!({"tag_name": tag, "prerelease": prerelease, "draft": draft, "html_url": tag});
        let releases = json!([
            release("v3.0.0", false, true),
            release("v2.0.0-beta.1", true, false),
            release("v1.10.0", false, false),
            release("v1.9.0", false, false),
            release("dev-build", true, false),
        ]);
        let find = |current: &str| find_newer(&releases, current).map(|release| release.version);
        assert_eq!(find("1.2.0").as_deref(), Some("1.10.0"));
        assert_eq!(find("1.10.0"), None);
        assert_eq!(find("1.10.0-beta.2").as_deref(), Some("2.0.0-beta.1"));
        assert_eq!(find("2.0.0"), None);
        assert_eq!(find_newer(&json!({"message": "rate limit"}), "1.0.0"), None);
    }
}
