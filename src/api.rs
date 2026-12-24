//! Requests to Twitch.

use std::sync::{Arc, RwLock};
use std::time::Duration;

use futures_util::future::try_join_all;
use rand::seq::IndexedRandom;
use reqwest::header::{ACCEPT, ACCEPT_LANGUAGE, HeaderMap, HeaderValue, SET_COOKIE};
use reqwest::{Client, Method, StatusCode};
use serde_json::{Value, json};
use tokio::sync::Semaphore;
use tokio::time::{Instant, sleep, sleep_until};

use crate::events::Events;
use crate::i18n::tf;
use crate::storage::{Session, Settings};
use crate::util::{Backoff, init_tls, random_string};

/// The Android app. Its users don't have to pass the integrity check of the website.
pub const CLIENT_ID: &str = "kd1unb4b3q4t58fwlpcbzcbnm76a8fp";
const USER_AGENTS: [&str; 4] = [
    "Dalvik/2.1.0 (Linux; U; Android 16; SM-S911B Build/TP1A.220624.014) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 16; SM-S938B Build/BP2A.250605.031) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 15; SM-G990B Build/AP3A.240905.015.A2) tv.twitch.android.app/31.8.0/3108006",
    "Dalvik/2.1.0 (Linux; U; Android 15; SM-A566E Build/AP3A.240905.015.A2) tv.twitch.android.app/31.8.0/3108006",
];

/// Twitch breaks everything if one runs into their rate limit. These values are known to be safe.
const GQL_REQUESTS: usize = 5;
const GQL_WINDOW: Duration = Duration::from_secs(1);
/// Operations that Twitch accepts in a single request.
const GQL_BATCH: usize = 20;
/// How often errors that may or may not be permanent are retried.
const GQL_FLAKY_RETRIES: u32 = 3;

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("the login is not valid anymore")]
    Unauthorized,
    #[error("Twitch reported an error: {0}")]
    Gql(String),
    #[error("unexpected answer from Twitch: {0}")]
    Unexpected(String),
    #[error("request failed: {0:#}")]
    Request(#[from] reqwest::Error),
}

pub type ApiResult<T> = Result<T, ApiError>;

/// Addresses of all services, which are replaced when testing.
#[derive(Debug, Clone)]
pub struct Endpoints {
    pub website: String,
    pub accounts: String,
    pub gql: String,
    pub playlists: String,
    pub pubsub: String,
}

impl Endpoints {
    #[cfg(debug_assertions)]
    pub fn test_server(address: &str) -> Self {
        let http = format!("http://{address}");
        Self {
            website: http.clone(),
            accounts: http.clone(),
            gql: format!("{http}/gql"),
            playlists: format!("{http}/hls"),
            pubsub: format!("ws://{address}/pubsub"),
        }
    }
}

impl Default for Endpoints {
    fn default() -> Self {
        // a development build can use the imitation of Twitch from the tests
        #[cfg(debug_assertions)]
        if let Ok(address) = std::env::var("TDM_TEST_SERVER") {
            return Self::test_server(&address);
        }
        Self {
            website: "https://www.twitch.tv".into(),
            accounts: "https://id.twitch.tv".into(),
            gql: "https://gql.twitch.tv/gql".into(),
            playlists: "https://usher.ttvnw.net/api/channel/hls".into(),
            pubsub: "wss://pubsub-edge.twitch.tv/v1".into(),
        }
    }
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }

    pub fn json(&self) -> ApiResult<Value> {
        serde_json::from_slice(&self.body).map_err(|_| {
            let start: String = self.text().chars().take(200).collect();
            ApiError::Unexpected(format!("{} {start:?}", self.status))
        })
    }
}

pub struct Api {
    client: Client,
    pub endpoints: Endpoints,
    events: Events,
    limiter: Arc<Semaphore>,
    session: RwLock<Session>,
    session_id: String,
}

/// The parameters may contain access tokens, which must not end up in a log file.
fn without_query(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

fn is_certificate_error(error: &reqwest::Error) -> bool {
    let mut source = std::error::Error::source(error);
    while let Some(error) = source {
        if error.to_string().contains("certificate") {
            return true;
        }
        source = error.source();
    }
    false
}

impl Api {
    pub fn new(
        settings: &Settings,
        session: Session,
        endpoints: Endpoints,
        events: Events,
    ) -> ApiResult<Self> {
        init_tls();
        let quality = u64::from(settings.connection_quality.clamp(1, 6));
        let user_agent = USER_AGENTS.choose(&mut rand::rng()).expect("not empty");
        let mut builder = Client::builder()
            .user_agent(*user_agent)
            .cookie_store(true)
            .connect_timeout(Duration::from_secs(5 * quality))
            .timeout(Duration::from_secs(10 * quality));
        if !settings.proxy.is_empty() {
            builder = builder.proxy(reqwest::Proxy::all(&settings.proxy)?);
        }
        Ok(Self {
            client: builder.build()?,
            endpoints,
            events,
            limiter: Arc::new(Semaphore::new(GQL_REQUESTS)),
            session: RwLock::new(session),
            session_id: random_string(b"0123456789abcdef", 16),
        })
    }

    pub fn session(&self) -> Session {
        self.session.read().unwrap().clone()
    }

    pub fn set_token(&self, token: Option<String>) {
        self.session.write().unwrap().access_token = token;
    }

    /// Sends a request, and repeats it for as long as Twitch can't be reached.
    pub async fn request(
        &self,
        method: Method,
        url: &str,
        headers: HeaderMap,
        body: Option<&Value>,
    ) -> ApiResult<Reply> {
        let mut backoff = Backoff::new(Duration::from_secs(3 * 60));
        loop {
            let mut request = self.client.request(method.clone(), url).headers(headers.clone());
            if let Some(body) = body {
                request = request.json(body);
            }
            let answer = async {
                let response = request.send().await?;
                let (status, headers) = (response.status(), response.headers().clone());
                Ok(Reply { status, headers, body: response.bytes().await?.to_vec() })
            };
            let answer: Result<Reply, reqwest::Error> = answer.await;
            let delay = backoff.next();
            let seconds = delay.as_secs_f64().round().to_string();
            match answer {
                Ok(reply) if !reply.status.is_server_error() => return Ok(reply),
                Ok(reply) => {
                    log::warn!("{} answered with {}", without_query(url), reply.status);
                    self.events.log(tf("error/site_down", &[("seconds", &seconds)]));
                }
                Err(error) if error.is_builder() || is_certificate_error(&error) => {
                    return Err(error.into());
                }
                Err(error) => {
                    let error = error.without_url();
                    log::warn!("Request to {} failed: {error:#}", without_query(url));
                    // quick retries happen every now and then, no need to show them
                    if backoff.steps() > 1 {
                        let host = url.split('/').take(3).collect::<Vec<_>>().join("/");
                        let values = [("seconds", seconds.as_str()), ("url", host.as_str())];
                        self.events.log(tf("error/no_connection", &values));
                    }
                }
            }
            sleep(delay).await;
        }
    }

    pub async fn get(&self, url: &str) -> ApiResult<Reply> {
        self.request(Method::GET, url, HeaderMap::new(), None).await
    }

    fn headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
        headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US"));
        headers.insert("Client-Id", HeaderValue::from_static(CLIENT_ID));
        let mut insert = |name: &'static str, value: &str| {
            if let Ok(value) = HeaderValue::from_str(value) {
                headers.insert(name, value);
            }
        };
        insert("Client-Session-Id", &self.session_id);
        if let Some(device_id) = &self.session.read().unwrap().device_id {
            insert("X-Device-Id", device_id);
        }
        headers
    }

    /// Requests the ID that Twitch assigns to every device.
    pub async fn ensure_device_id(&self) -> ApiResult<()> {
        if self.session.read().unwrap().device_id.is_some() {
            return Ok(());
        }
        let url = self.endpoints.website.clone();
        let reply = self.request(Method::GET, &url, self.headers(), None).await?;
        let device_id = reply
            .headers
            .get_all(SET_COOKIE)
            .iter()
            .filter_map(|cookie| cookie.to_str().ok()?.strip_prefix("unique_id="))
            .filter_map(|cookie| cookie.split(';').next())
            .find(|value| !value.is_empty())
            .ok_or_else(|| ApiError::Unexpected("no device ID received".into()))?;
        self.session.write().unwrap().device_id = Some(device_id.to_owned());
        Ok(())
    }

    /// Checks the access token, and returns the ID of the user that it belongs to.
    pub async fn validate(&self) -> ApiResult<u64> {
        let token = self.session().access_token.ok_or(ApiError::Unauthorized)?;
        let mut headers = HeaderMap::new();
        let value = HeaderValue::from_str(&format!("OAuth {token}"));
        headers.insert("Authorization", value.map_err(|_| ApiError::Unauthorized)?);
        let url = format!("{}/oauth2/validate", self.endpoints.accounts);
        let reply = self.request(Method::GET, &url, headers, None).await?;
        if reply.status == StatusCode::UNAUTHORIZED {
            return Err(ApiError::Unauthorized);
        }
        let data = reply.json()?;
        if data["client_id"].as_str() != Some(CLIENT_ID) {
            log::info!("The access token belongs to a different client");
            return Err(ApiError::Unauthorized);
        }
        crate::model::parse_id(&data["user_id"])
            .ok_or_else(|| ApiError::Unexpected("no user ID received".into()))
    }

    /// Makes Twitch forget the access token.
    pub async fn revoke(&self) -> ApiResult<()> {
        if let Some(token) = self.session().access_token {
            let form = [("client_id", CLIENT_ID), ("token", token.as_str())];
            let url = format!("{}/oauth2/revoke", self.endpoints.accounts);
            let response = self.client.post(url).form(&form).send().await?;
            if !response.status().is_success() {
                log::error!("Failed to revoke the access token: {}", response.status());
            }
        }
        Ok(())
    }

    /// Sends operations that fit into a single request. Only the ones that failed are repeated.
    async fn gql_request(&self, operations: &[Value]) -> ApiResult<Vec<ApiResult<Value>>> {
        let mut results: Vec<Option<ApiResult<Value>>> = operations.iter().map(|_| None).collect();
        let mut backoff = Backoff::new(Duration::from_secs(60));
        let mut flaky_retries = GQL_FLAKY_RETRIES;
        loop {
            let pending: Vec<usize> =
                (0..results.len()).filter(|i| results[*i].is_none()).collect();
            if pending.is_empty() {
                return Ok(results.into_iter().flatten().collect());
            }
            let body = match pending[..] {
                [index] => operations[index].clone(),
                _ => pending.iter().map(|i| operations[*i].clone()).collect(),
            };
            let answers = match self.gql_send(&body).await? {
                Value::Array(answers) => answers,
                answer => vec![answer],
            };
            if answers.len() != pending.len() {
                let message = answers[0]["message"].as_str().unwrap_or("incomplete answer");
                return Err(ApiError::Gql(message.to_owned()));
            }
            let mut delay = backoff.next();
            let mut flaky = false;
            for (index, answer) in pending.into_iter().zip(answers) {
                let name = operations[index]["operationName"].as_str().unwrap_or_default();
                results[index] = match classify(answer) {
                    Outcome::Done(answer) => Some(Ok(answer)),
                    Outcome::Failed(error) => Some(Err(ApiError::Gql(format!("{name}: {error}")))),
                    Outcome::Flaky(error) if flaky_retries == 0 => {
                        Some(Err(ApiError::Gql(format!("{name}: {error}"))))
                    }
                    Outcome::Flaky(error) => {
                        log::warn!("Retrying {name} because of: {error}");
                        flaky = true;
                        None
                    }
                    Outcome::Retry(error) => {
                        log::info!("Retrying {name} because of: {error}");
                        None
                    }
                };
            }
            if flaky {
                flaky_retries -= 1;
                delay = delay.max(Duration::from_secs(5));
            }
            if results.iter().any(Option::is_none) {
                sleep(delay).await;
            }
        }
    }

    async fn gql_send(&self, body: &Value) -> ApiResult<Value> {
        let token = self.session().access_token;
        // public information is enough for the tests with the real Twitch
        if token.is_none() && !cfg!(test) {
            return Err(ApiError::Unauthorized);
        }
        let mut headers = self.headers();
        let website = HeaderValue::from_str(&self.endpoints.website);
        if let Ok(website) = website {
            headers.insert("Origin", website.clone());
            headers.insert("Referer", website);
        }
        if let Some(token) = token {
            let value = HeaderValue::from_str(&format!("OAuth {token}"));
            headers.insert("Authorization", value.map_err(|_| ApiError::Unauthorized)?);
        }
        let permit = self.limiter.clone().acquire_owned().await.expect("never closed");
        let window = Instant::now() + GQL_WINDOW;
        let reply = self.request(Method::POST, &self.endpoints.gql, headers, Some(body)).await;
        // a finished request still counts until the end of its time window
        tokio::spawn(async move {
            sleep_until(window).await;
            drop(permit);
        });
        let reply = reply?;
        if reply.status == StatusCode::UNAUTHORIZED {
            return Err(ApiError::Unauthorized);
        }
        reply.json()
    }

    pub async fn gql(&self, operation: Value) -> ApiResult<Value> {
        self.gql_request(&[operation]).await?.remove(0)
    }

    /// Sends any number of operations, and returns their results in the same order.
    pub async fn gql_all(&self, operations: &[Value]) -> ApiResult<Vec<ApiResult<Value>>> {
        let batches = operations.chunks(GQL_BATCH).map(|batch| self.gql_request(batch));
        Ok(try_join_all(batches).await?.into_iter().flatten().collect())
    }
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Done(Value),
    /// A temporary problem.
    Retry(String),
    /// Often temporary, but can also mean that the operation doesn't work anymore.
    Flaky(String),
    Failed(String),
}

fn classify(mut answer: Value) -> Outcome {
    if let Some(error) = answer["error"].as_str() {
        let message = answer["message"].as_str().unwrap_or_default();
        return Outcome::Failed(format!("{error}: {message}"));
    }
    let Some(errors) = answer["errors"].as_array().cloned() else {
        return Outcome::Done(answer);
    };
    for error in &errors {
        let message = error["message"].as_str().unwrap_or_default().to_owned();
        match message.as_str() {
            "service error" | "PersistedQueryNotFound" => return Outcome::Flaky(message),
            "service timeout"
            | "request cancelled"
            | "service unavailable"
            | "context deadline exceeded" => return Outcome::Retry(message),
            "server error" => {
                // only a part of the answer is missing
                let path = error["path"].as_array().cloned().unwrap_or_default();
                let part = path.iter().try_fold(&mut answer["data"], |data, key| match key {
                    Value::String(key) => data.get_mut(key.as_str()),
                    key => data.get_mut(key.as_u64()? as usize),
                });
                if let Some(part) = part {
                    *part = Value::Null;
                }
                return Outcome::Done(answer);
            }
            _ => {}
        }
    }
    Outcome::Failed(json!(errors).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_classified() {
        let errors = |message: &str| json!({"errors": [{"message": message}]});
        assert!(matches!(classify(json!({"data": {}})), Outcome::Done(_)));
        assert!(matches!(classify(errors("service error")), Outcome::Flaky(_)));
        assert!(matches!(classify(errors("service timeout")), Outcome::Retry(_)));
        assert!(matches!(classify(errors("failed integrity check")), Outcome::Failed(_)));
        let unauthorized = json!({"error": "Unauthorized", "message": "token is invalid"});
        assert_eq!(
            classify(unauthorized),
            Outcome::Failed("Unauthorized: token is invalid".into())
        );
    }

    #[test]
    fn partial_answers_are_used() {
        let answer = json!({
            "data": {"users": [{"name": "a", "drops": 1}, {"name": "b", "drops": 2}]},
            "errors": [{"message": "server error", "path": ["users", 1, "drops"]}],
        });
        let Outcome::Done(answer) = classify(answer) else { panic!() };
        assert_eq!(answer["data"]["users"][0]["drops"], 1);
        assert_eq!(answer["data"]["users"][1]["drops"], Value::Null);
    }
}
