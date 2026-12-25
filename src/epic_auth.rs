use crate::endpoints::{
    write_private_file, AppConfig, EPIC_LAUNCHER_CLIENT_ID, EPIC_LAUNCHER_CLIENT_SECRET,
    EPIC_TOKEN_REFRESH_MARGIN_SECS,
};
use crate::http_client::HttpClient;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::STANDARD as BASE64_STD;
use base64::Engine;
use percent_encoding::{utf8_percent_encode, NON_ALPHANUMERIC};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EpicSession {
    pub access_token: String,
    pub refresh_token: String,
    pub account_id: String,
    pub display_name: String,
    /// Unix UTC timestamp (seconds) when `access_token` expires.
    pub expires_at_unix: i64,
}

impl EpicSession {
    pub fn load() -> Self {
        let path = AppConfig::epic_auth_path();
        if let Ok(raw) = fs::read_to_string(&path) {
            if let Ok(sess) = serde_json::from_str::<Self>(&raw) {
                return sess;
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<()> {
        let path = AppConfig::epic_auth_path();
        write_private_file(&path, &serde_json::to_vec_pretty(self)?)
            .with_context(|| format!("Failed saving Epic session to {}", path.display()))
    }

    pub fn clear() -> Result<()> {
        let path = AppConfig::epic_auth_path();
        if path.exists() {
            fs::remove_file(&path)?;
        }
        Ok(())
    }

    pub fn is_logged_in(&self) -> bool {
        !self.account_id.is_empty()
            && (!self.access_token.is_empty() || !self.refresh_token.is_empty())
    }

    pub fn needs_refresh(&self) -> bool {
        let now = now_unix_secs();
        self.access_token.is_empty()
            || (self.expires_at_unix - now) < EPIC_TOKEN_REFRESH_MARGIN_SECS
    }

    /// Returns a valid bearer token, refreshing via `refresh_token` if close to expiry.
    pub fn ensure_valid_token(&mut self, http: &HttpClient, config: &AppConfig) -> Result<String> {
        if !self.is_logged_in() {
            bail!("Not signed in to Epic Games / Fab. Click 'Sign in to Epic (Fab)' first.");
        }
        if !self.needs_refresh() {
            return Ok(self.access_token.clone());
        }
        if self.refresh_token.is_empty() {
            bail!("Epic session expired and has no refresh_token. Please sign in again.");
        }
        let refreshed = exchange_oauth_form(
            http,
            &config.epic_oauth_host,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", self.refresh_token.as_str()),
                ("token_type", "eg1"),
            ],
        )?;
        *self = refreshed;
        self.save()?;
        Ok(self.access_token.clone())
    }

    /// Confirms the stored Epic session is actually accepted by Epic's OAuth verify endpoint.
    pub fn verify_session_live(&mut self, http: &HttpClient, config: &AppConfig) -> Result<()> {
        let token = self.ensure_valid_token(http, config)?;
        let url = format!(
            "{}/account/api/oauth/verify",
            config.epic_oauth_host.trim_end_matches('/')
        );
        let auth = format!("Bearer {token}");
        let resp = http.get_json(&url, Some(&auth))?;
        if resp.status == 401 {
            bail!("Epic session expired or revoked (HTTP 401). Please sign in again.");
        }
        if !resp.is_success() {
            bail!(
                "Epic verify failed (HTTP {}): {}",
                resp.status,
                resp.body_preview(180)
            );
        }
        Ok(())
    }
}

/// Official Epic Games Launcher OAuth login URL; after login, Epic displays JSON containing `authorizationCode`.
pub fn epic_login_url() -> String {
    let redirect = format!(
        "https://www.epicgames.com/id/api/redirect?clientId={}&responseType=code",
        EPIC_LAUNCHER_CLIENT_ID
    );
    let encoded = utf8_percent_encode(&redirect, NON_ALPHANUMERIC);
    format!("https://www.epicgames.com/id/login?redirectUrl={encoded}")
}

/// Accepts either the bare 32-char alphanumeric `authorizationCode` OR the entire JSON page
/// Epic displays after browser login (`{"redirectUrl":...,"authorizationCode":"..."}`).
pub fn parse_authorization_code(input: &str) -> Result<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        bail!("Authorization code is empty.");
    }

    let extracted = if trimmed.starts_with('{') {
        let json: Value = serde_json::from_str(trimmed)
            .context("Pasted JSON from Epic login page is malformed")?;
        json.get("authorizationCode")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string()
    } else {
        trimmed
            .trim_matches(|c| c == '"' || c == '\'')
            .trim()
            .to_string()
    };

    if extracted.is_empty() || !extracted.bytes().all(|b| b.is_ascii_alphanumeric()) {
        bail!(
            "Invalid Epic authorizationCode. Paste either the alphanumeric code or the full JSON shown on Epic's redirect page."
        );
    }
    Ok(extracted)
}

/// Exchanges a pasted `authorizationCode` for a persistent `EpicSession`.
pub fn login_with_authorization_code(
    http: &HttpClient,
    config: &AppConfig,
    raw_code_or_json: &str,
) -> Result<EpicSession> {
    let code = parse_authorization_code(raw_code_or_json)?;
    let session = exchange_oauth_form(
        http,
        &config.epic_oauth_host,
        &[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("token_type", "eg1"),
        ],
    )?;
    session.save()?;
    Ok(session)
}

fn exchange_oauth_form(
    http: &HttpClient,
    oauth_host: &str,
    params: &[(&str, &str)],
) -> Result<EpicSession> {
    let basic_creds = BASE64_STD.encode(format!(
        "{}:{}",
        EPIC_LAUNCHER_CLIENT_ID, EPIC_LAUNCHER_CLIENT_SECRET
    ));
    let auth_header = format!("Basic {basic_creds}");
    let url = format!("{}/account/api/oauth/token", oauth_host.trim_end_matches('/'));

    let form_body: String = params
        .iter()
        .map(|(k, v)| {
            format!(
                "{}={}",
                utf8_percent_encode(k, NON_ALPHANUMERIC),
                utf8_percent_encode(v, NON_ALPHANUMERIC)
            )
        })
        .collect::<Vec<_>>()
        .join("&");

    let resp = http.request(
        "POST",
        &url,
        &[
            ("Authorization", auth_header.as_str()),
            ("Content-Type", "application/x-www-form-urlencoded"),
            ("Accept", "application/json"),
        ],
        Some(form_body.as_bytes()),
    )?;

    let json: Value = resp.json().unwrap_or(Value::Null);
    if !resp.is_success() || json.get("errorCode").is_some() {
        let msg = json
            .get("errorMessage")
            .or_else(|| json.get("errorCode"))
            .and_then(Value::as_str)
            .unwrap_or("Epic OAuth token exchange failed");
        bail!("Epic login error (HTTP {}): {}", resp.status, msg);
    }

    let access_token = json
        .get("access_token")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Epic OAuth response missing access_token"))?
        .to_string();
    let refresh_token = json
        .get("refresh_token")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Epic OAuth response missing refresh_token"))?
        .to_string();
    let account_id = json
        .get("account_id")
        .and_then(Value::as_str)
        .ok_or_else(|| anyhow!("Epic OAuth response missing account_id"))?
        .to_string();
    let display_name = json
        .get("displayName")
        .and_then(Value::as_str)
        .unwrap_or(&account_id)
        .to_string();

    let expires_at_unix = if let Some(iso) = json.get("expires_at").and_then(Value::as_str) {
        parse_iso8601_utc(iso).unwrap_or_else(|| {
            let expires_in = json
                .get("expires_in")
                .and_then(Value::as_i64)
                .unwrap_or(7200);
            now_unix_secs() + expires_in
        })
    } else {
        let expires_in = json
            .get("expires_in")
            .and_then(Value::as_i64)
            .unwrap_or(7200);
        now_unix_secs() + expires_in
    };

    Ok(EpicSession {
        access_token,
        refresh_token,
        account_id,
        display_name,
        expires_at_unix,
    })
}

fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Parses ISO-8601 UTC timestamp such as `"2026-12-24T19:30:00.000Z"` into Unix epoch seconds
/// using Howard Hinnant's civil-from-days algorithm (zero external date library bloat).
pub fn parse_iso8601_utc(iso: &str) -> Option<i64> {
    let s = iso.trim();
    if s.len() < 19 {
        return None;
    }
    let year: i32 = s.get(0..4)?.parse().ok()?;
    if s.as_bytes().get(4)? != &b'-' {
        return None;
    }
    let month: u32 = s.get(5..7)?.parse().ok()?;
    if s.as_bytes().get(7)? != &b'-' {
        return None;
    }
    let day: u32 = s.get(8..10)?.parse().ok()?;
    let hour: u32 = s.get(11..13)?.parse().ok()?;
    let minute: u32 = s.get(14..16)?.parse().ok()?;
    let second: u32 = s.get(17..19)?.parse().ok()?;

    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }

    let y = year - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u32;
    let mp = if month > 2 { month - 3 } else { month + 9 };
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = (era as i64) * 146097 + (doe as i64) - 719468;

    Some(days * 86_400 + (hour as i64) * 3600 + (minute as i64) * 60 + (second as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_auth_code_and_json() {
        assert_eq!(
            parse_authorization_code("a1b2c3d4e5f60123456789abcdef0123").unwrap(),
            "a1b2c3d4e5f60123456789abcdef0123"
        );
        let json = r#"{"redirectUrl":"https://localhost","authorizationCode":"DeadBeef123456","sid":null}"#;
        assert_eq!(parse_authorization_code(json).unwrap(), "DeadBeef123456");
    }

    #[test]
    fn parses_iso8601_timestamps() {
        assert_eq!(parse_iso8601_utc("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(
            parse_iso8601_utc("2026-12-24T17:46:00.000Z"),
            Some(1_798_134_360)
        );
    }
}
