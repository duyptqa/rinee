//! The one request that finds rinee's releases: GitHub's list of them.

use std::time::Duration;

use reqwest::StatusCode;
use reqwest::header::{ACCEPT, ETAG, IF_NONE_MATCH};

use super::release::{REPO, Release, from_github};

/// What GitHub answered.
pub enum Answer {
    /// The list is the one the ETag was of.
    Unchanged,
    Changed {
        etag: Option<String>,
        releases: Vec<Release>,
    },
}

/// Asks GitHub for the releases, as `user_agent` (GitHub requires one),
/// with the ETag of the last answer: an unchanged list doesn't count
/// against the hourly limit of requests.
pub async fn fetch(user_agent: &str, etag: Option<&str>) -> Result<Answer, String> {
    let client = reqwest::Client::builder()
        .user_agent(user_agent)
        .timeout(Duration::from_secs(30))
        .build()
        .map_err(|e| e.to_string())?;
    let mut request = client
        .get(format!("https://api.github.com/repos/{REPO}/releases?per_page=100"))
        .header(ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28");
    if let Some(etag) = etag {
        request = request.header(IF_NONE_MATCH, etag);
    }
    let response = request.send().await.map_err(|e| format!("Cannot reach GitHub: {e}"))?;
    match response.status() {
        StatusCode::NOT_MODIFIED => Ok(Answer::Unchanged),
        status if status.is_success() => {
            let etag = response.headers().get(ETAG).and_then(|v| v.to_str().ok()).map(str::to_owned);
            let body = response.bytes().await.map_err(|e| format!("Cannot read GitHub's answer: {e}"))?;
            Ok(Answer::Changed { etag, releases: from_github(&body)? })
        }
        StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS => {
            Err("GitHub refused the check for now (too many requests); try again later".to_owned())
        }
        status => Err(format!("GitHub answered {status}")),
    }
}
