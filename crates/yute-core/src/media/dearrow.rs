//! On-demand community branding, separate from YouTube identities.
//! API: https://dearrow.ajay.app/ and https://github.com/ajayyy/SponsorBlockServer.
//! No login tokens, background polling, or random-frame extraction.
use anyhow::{bail, Result};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::Duration;

const BRANDING: &str = "https://sponsor.ajay.app/api/branding";
const THUMB: &str = "https://dearrow-thumb.ajay.app/api/v1/getThumbnail";
const MAX_RESPONSE: usize = 512 * 1024;

#[derive(Debug, Default, PartialEq)]
pub struct Branding {
    pub title: Option<String>,
    pub thumbnail: Option<String>,
}

#[derive(Deserialize)]
struct Submission {
    #[serde(default)]
    original: bool,
    #[serde(default)]
    locked: bool,
    votes: i64,
    title: Option<String>,
    timestamp: Option<f64>,
}
impl Submission {
    fn trusted(&self) -> bool {
        self.locked || self.votes >= 0
    }
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Response {
    titles: Vec<Submission>,
    thumbnails: Vec<Submission>,
    #[serde(rename = "videoDuration")]
    duration: Option<f64>,
}

fn valid_id(id: &str) -> bool {
    id.len() == 11
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}
fn select(id: &str, response: Response) -> Branding {
    let title = response
        .titles
        .first()
        .filter(|s| s.trusted() && !s.original)
        .and_then(|s| s.title.as_ref())
        .map(|t| {
            t.chars()
                .filter(|c| !c.is_control())
                .take(300)
                .collect::<String>()
        })
        .filter(|t| !t.trim().is_empty());
    let thumbnail = response
        .thumbnails
        .first()
        .filter(|s| s.trusted() && !s.original)
        .and_then(|s| s.timestamp)
        .filter(|t| {
            t.is_finite() && *t >= 0.0 && response.duration.is_none_or(|d| d <= 0.0 || *t <= d)
        })
        .map(|t| format!("{THUMB}?videoID={id}&time={t}"));
    Branding { title, thumbnail }
}

pub async fn lookup(id: &str) -> Result<Branding> {
    if !valid_id(id) {
        bail!("DeArrow requires a YouTube video ID");
    }
    let hash = format!("{:x}", Sha256::digest(id.as_bytes()));
    let mut response = crate::http::client()
        .get(format!("{BRANDING}/{}", &hash[..4]))
        .timeout(Duration::from_secs(4))
        .send()
        .await?;
    if response.status() == reqwest::StatusCode::NOT_FOUND {
        return Ok(Branding::default());
    }
    response = response.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if bytes.len().saturating_add(chunk.len()) > MAX_RESPONSE {
            bail!("DeArrow response exceeds limit");
        }
        bytes.extend_from_slice(&chunk);
    }
    let mut response: std::collections::HashMap<String, Response> = serde_json::from_slice(&bytes)?;
    Ok(response
        .remove(id)
        .map(|r| select(id, r))
        .unwrap_or_default())
}

/// Validate thumbnail URL shape before using its ID for fallback or its
/// timestamp to validate a response. No server-provided arbitrary image URLs.
pub(crate) fn thumbnail_parts(raw: &str) -> Option<(String, f64)> {
    let url = reqwest::Url::parse(raw).ok()?;
    if url.scheme() != "https"
        || url.host_str() != Some("dearrow-thumb.ajay.app")
        || url.path() != "/api/v1/getThumbnail"
    {
        return None;
    }
    let mut id = None;
    let mut time = None;
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "videoID" if id.is_none() => id = Some(value.into_owned()),
            "time" if time.is_none() => time = value.parse::<f64>().ok(),
            _ => return None,
        }
    }
    let id = id.filter(|id| valid_id(id))?;
    let time = time.filter(|t| t.is_finite() && *t >= 0.0)?;
    Some((id, time))
}
pub(crate) fn matching_timestamp(expected: f64, header: Option<&str>) -> bool {
    header
        .and_then(|t| t.parse::<f64>().ok())
        .is_some_and(|t| t.is_finite() && (expected - t).abs() < 0.000001)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trusted_metadata_and_exact_timestamp_only() {
        let raw = r#"{"titles":[{"votes":1,"title":"Accurate title"}],"thumbnails":[{"votes":0,"timestamp":12.5}],"videoDuration":20}"#;
        let branding = select("VOLKJJvfAbg", serde_json::from_str(raw).unwrap());
        assert_eq!(branding.title.as_deref(), Some("Accurate title"));
        let (id, time) = thumbnail_parts(branding.thumbnail.as_deref().unwrap()).unwrap();
        assert_eq!((id.as_str(), time), ("VOLKJJvfAbg", 12.5));
        assert!(matching_timestamp(time, Some("12.5")));
        assert!(!matching_timestamp(time, Some("12.6")));
        assert!(!matching_timestamp(time, None));
        let raw = r#"{"titles":[{"votes":-1,"title":"Untrusted"}],"thumbnails":[{"votes":2,"timestamp":21}],"videoDuration":20}"#;
        assert_eq!(
            select("VOLKJJvfAbg", serde_json::from_str(raw).unwrap()),
            Branding::default()
        );
    }
}
