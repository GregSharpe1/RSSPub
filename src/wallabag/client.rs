use super::models::*;
use anyhow::{anyhow, Result};
use reqwest::{Client, StatusCode};
use std::time::Duration;
use tokio::time::sleep;

pub struct WallabagClient { pub base_url: String, username: String, password: String, client_id: String, client_secret: String, http: Client }

impl WallabagClient {
    pub fn new(config: &crate::models::WallabagConfig) -> Result<Self> {
        let base_url = config.base_url.trim().trim_end_matches('/').to_string();
        if url::Url::parse(&base_url).map(|u| u.scheme() == "http" || u.scheme() == "https").unwrap_or(false) == false { return Err(anyhow!("Wallabag URL must be an HTTP or HTTPS URL")); }
        let http = Client::builder().connect_timeout(Duration::from_secs(15)).timeout(Duration::from_secs(60)).user_agent(format!("RSSPub/{}", env!("CARGO_PKG_VERSION"))).build()?;
        Ok(Self { base_url, username: config.username.clone(), password: config.password.clone(), client_id: config.client_id.clone(), client_secret: config.client_secret.clone(), http })
    }

    pub async fn authenticate(&self) -> Result<AccessToken> {
        let form = [
            ("grant_type", "password"),
            ("client_id", self.client_id.as_str()),
            ("client_secret", self.client_secret.as_str()),
            ("username", self.username.as_str()),
            ("password", self.password.as_str()),
        ];
        let response = self.http.post(format!("{}/oauth/v2/token", self.base_url)).form(&form).send().await?;
        if !response.status().is_success() { return Err(anyhow!("Wallabag authentication failed (HTTP {})", response.status())); }
        Ok(AccessToken { value: response.json::<TokenResponse>().await?.access_token })
    }

    pub async fn list_entries(&self, token: &AccessToken, page: u32, per_page: u32, unread_only: bool) -> Result<WallabagEntriesPage> {
        let mut request = self.http.get(format!("{}/api/entries.json", self.base_url)).bearer_auth(&token.value).query(&[("page", page.to_string()), ("perPage", per_page.to_string())]);
        if unread_only { request = request.query(&[("archive", "0")]); }
        self.send_json_with_retry(request).await
    }

    pub async fn archive_entry(&self, token: &AccessToken, entry_id: i64) -> Result<()> { self.mutation(token, &format!("{}/api/entries/{}/archive", self.base_url, entry_id), reqwest::Method::PATCH, None).await }
    pub async fn remove_tag(&self, token: &AccessToken, entry_id: i64, tag: &str) -> Result<()> { self.mutation(token, &format!("{}/api/entries/{}/tags", self.base_url, entry_id), reqwest::Method::DELETE, Some(vec![("tag", tag)])).await }

    async fn mutation(&self, token: &AccessToken, url: &str, method: reqwest::Method, form: Option<Vec<(&str, &str)>>) -> Result<()> {
        let mut request = self.http.request(method, url).bearer_auth(&token.value);
        if let Some(form) = form { request = request.form(&form); }
        let response = request.send().await?;
        if response.status().is_success() { Ok(()) } else { Err(anyhow!("Wallabag request failed (HTTP {})", response.status())) }
    }

    async fn send_json_with_retry<T: serde::de::DeserializeOwned>(&self, request: reqwest::RequestBuilder) -> Result<T> {
        let request = request.build()?;
        for attempt in 0..3 {
            let response = self.http.execute(request.try_clone().ok_or_else(|| anyhow!("Unable to retry Wallabag request"))?).await?;
            if response.status().is_success() { return Ok(response.json().await?); }
            if response.status() == StatusCode::TOO_MANY_REQUESTS { if let Some(value) = response.headers().get("retry-after").and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<u64>().ok()) { sleep(Duration::from_secs(value.min(60))).await; } return Err(anyhow!("Wallabag rate limit reached")); }
            if response.status().is_server_error() && attempt < 2 { sleep(Duration::from_millis(200 * 2u64.pow(attempt))).await; continue; }
            return Err(anyhow!("Wallabag request failed (HTTP {})", response.status()));
        }
        Err(anyhow!("Wallabag request failed after retries"))
    }
}
