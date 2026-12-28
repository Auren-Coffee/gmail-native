//! The account's own Google profile photo.
//!
//! Gmail's API has no photo, so this asks Google's `userinfo` endpoint for the picture URL
//! (needs the optional `userinfo.profile` scope) and then downloads that image. Two hosts
//! beyond the Gmail ones are involved, both Google's: `www.googleapis.com` for the URL and
//! `*.googleusercontent.com` for the image. A token granted before the scope existed simply
//! gets a 401/403 here, which callers treat as "no photo".

use std::time::Duration;

use reqwest::Method;
use serde::Deserialize;

use super::client::{Body, GmailClient, RetryPolicy, Spec};
use crate::errors::{AppError, Result};

const USERINFO_BASE: &str = "https://www.googleapis.com";
const USERINFO_PATH: &str = "/oauth2/v3/userinfo";
/// A 64x64 thumbnail is made from the picture, so anything bigger than this is not a profile
/// photo worth downloading.
const MAX_PICTURE_BYTES: usize = 512 * 1024;

#[derive(Deserialize)]
struct UserInfo {
    picture: Option<String>,
}

/// Only Google's own image hosts, over HTTPS, are ever fetched.
pub fn is_google_image_url(url: &str) -> bool {
    url::Url::parse(url).ok().is_some_and(|parsed| {
        parsed.scheme() == "https"
            && parsed.host_str().is_some_and(|host| {
                host == "googleusercontent.com" || host.ends_with(".googleusercontent.com")
            })
    })
}

/// A client for picture downloads: a redirect is only followed to another Google image host.
fn picture_client() -> Result<reqwest::Client> {
    Ok(reqwest::Client::builder()
        .https_only(true)
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.previous().len() < 3 && is_google_image_url(attempt.url().as_str()) {
                attempt.follow()
            } else {
                attempt.error("redirect to a disallowed address")
            }
        }))
        .build()?)
}

impl GmailClient {
    /// The URL of the account's profile picture, if it has one and the scope allows it.
    pub async fn profile_picture_url(&self) -> Result<Option<String>> {
        let spec = Spec {
            method: Method::GET,
            base: USERINFO_BASE,
            path: USERINFO_PATH,
            query: &[],
            body: Body::Empty,
            policy: RetryPolicy::Idempotent,
            timeout: None,
        };
        let info: UserInfo = self.call(&spec).await.map_err(|failure| failure.error)?;
        Ok(info.picture.filter(|url| is_google_image_url(url)))
    }

    /// Downloads the picture at `url` (must pass [`is_google_image_url`]).
    pub async fn download_picture(&self, url: &str) -> Result<Vec<u8>> {
        if !is_google_image_url(url) {
            return Err(AppError::Decode);
        }
        let mut response = picture_client()?.get(url).send().await?;
        if !response.status().is_success() {
            return Err(AppError::Api {
                status: response.status().as_u16(),
                message: "profile picture unavailable".to_owned(),
            });
        }
        // Read piece by piece so an oversized body is dropped as soon as it passes the cap.
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            if bytes.len() + chunk.len() > MAX_PICTURE_BYTES {
                return Err(AppError::Decode);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_google_image_hosts_over_https_are_accepted() {
        assert!(is_google_image_url(
            "https://lh3.googleusercontent.com/a/abc=s96-c"
        ));
        assert!(!is_google_image_url(
            "http://lh3.googleusercontent.com/a/abc"
        ));
        assert!(!is_google_image_url("https://evilgoogleusercontent.com/a"));
        assert!(!is_google_image_url(
            "https://example.org/googleusercontent.com"
        ));
        assert!(!is_google_image_url("not a url"));
    }
}
