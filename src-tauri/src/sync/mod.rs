use reqwest::{
    header::{HeaderMap, HeaderValue, ACCEPT, COOKIE, REFERER, USER_AGENT},
    Client,
};
use serde_json::Value;
use tokio::time::{sleep, Duration};

use crate::models::{AccountConfig, RemoteData, SyncError};

mod atcoder;
mod codeforces;
mod leetcode;
mod luogu;
mod metadata_cache;
mod nowcoder;
pub(crate) mod qoj;
pub(crate) mod qoj_browser;
pub(crate) mod qoj_cookie;
pub(crate) mod service;
pub(crate) mod relationships;


pub async fn fetch_platform(
    client: &Client,
    account: &AccountConfig,
    full: bool,
    cursor: i64,
    cache_dir: &std::path::Path,
) -> Result<RemoteData, SyncError> {
    match account.platform.as_str() {
        "atcoder" => atcoder::fetch(client, account, full, cursor, cache_dir).await,
        "codeforces" => codeforces::fetch(client, account, full, cursor).await,
        "luogu" => luogu::fetch(client, account, full, cursor).await,
        "nowcoder" => nowcoder::fetch(client, account, full, cursor, cache_dir).await,
        "qoj" => qoj::fetch(client, account, full, cursor).await,
        "leetcode" => leetcode::fetch(client, account, full, cursor).await,
        _ => Err(SyncError::error("不支持的平台")),
    }
}

pub fn browser_headers() -> HeaderMap {
    let mut h = HeaderMap::new();
    h.insert(USER_AGENT, HeaderValue::from_static("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 Chrome/151 Safari/537.36 OJ-Insight/0.5"));
    h.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/json;q=0.9,*/*;q=0.8",
        ),
    );
    h
}

pub fn with_cookie(mut h: HeaderMap, cookie: &str) -> HeaderMap {
    let cookie = cookie.trim();
    if !cookie.is_empty() {
        if let Ok(v) = normalize_qoj_cookie(cookie).and_then(|value| HeaderValue::from_str(&value).map_err(|_| "QOJ Cookie 格式无效".to_string())) {
            h.insert(COOKIE, v);
        }
    }
    h
}

pub fn normalize_qoj_cookie(cookie: &str) -> Result<String, String> {
    let invalid = || "QOJ Cookie 格式无效；请填写完整的 cookie_name=cookie_value，多个 Cookie 用分号分隔".to_string();
    // Reject controls before trimming, so pasted newlines never reach a header.
    if cookie.bytes().any(|byte| byte.is_ascii_control()) { return Err(invalid()); }
    let cookie = cookie.trim();
    let cookie = if cookie.get(..7).is_some_and(|prefix| prefix.eq_ignore_ascii_case("Cookie:")) {
        cookie[7..].trim()
    } else { cookie };
    let mut pairs = Vec::new();
    for part in cookie.split(';') {
        let part = part.trim();
        if part.is_empty() { continue; }
        let (name, value) = part.split_once('=').ok_or_else(invalid)?;
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() || !name.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&byte))
            || value.bytes().any(|byte| !byte.is_ascii() || byte < 0x21 || byte == 0x7f) {
            return Err(invalid());
        }
        pairs.push(format!("{name}={value}"));
    }
    if pairs.is_empty() { return Err(invalid()); }
    let normalized = pairs.join("; ");
    HeaderValue::from_str(&normalized).map_err(|_| invalid())?;
    Ok(normalized)
}

#[cfg(test)]
mod qoj_cookie_tests {
    use super::{browser_headers, normalize_qoj_cookie, with_cookie, COOKIE};

    #[test]
    fn preserves_arbitrary_names_and_padded_values() {
        for name in ["__Host-UOJSESSID", "future_session_name"] {
            let input = format!("Cookie: {name} = abc==; preference=dark; ");
            let expected = format!("{name}=abc==; preference=dark");
            assert_eq!(normalize_qoj_cookie(&input).unwrap(), expected);
            assert_eq!(with_cookie(browser_headers(), &input).get(COOKIE).unwrap().to_str().unwrap(), expected);
        }
    }

    #[test]
    fn rejects_missing_names_malformed_pairs_and_header_injection() {
        for input in ["abc123", "=value", "bad name=value", "session=abc; missing_pair", "session=abc\r\nInjected: yes", "session=abc\n", "; ;"] {
            assert!(normalize_qoj_cookie(input).is_err(), "invalid cookie accepted");
        }
    }
}

pub fn with_raw_cookie(mut h: HeaderMap, cookie: &str) -> HeaderMap {
    let cookie = cookie.trim();
    if !cookie.is_empty() {
        if let Ok(v) = HeaderValue::from_str(cookie) {
            h.insert(COOKIE, v);
        }
    }
    h
}

pub fn with_referer(mut h: HeaderMap, referer: &str) -> HeaderMap {
    if let Ok(value) = HeaderValue::from_str(referer) {
        h.insert(REFERER, value);
    }
    h
}

pub async fn get_text(client: &Client, url: &str, headers: HeaderMap) -> Result<String, SyncError> {
    let resp = client
        .get(url)
        .headers(headers)
        .send()
        .await
        .map_err(|e| SyncError::error(format!("网络请求失败：{e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| SyncError::error(format!("读取上游响应失败：{e}")))?;
    if !status.is_success() {
        return Err(SyncError::error(format!(
            "上游 HTTP {}：{}",
            status.as_u16(),
            host(url)
        )));
    }
    Ok(text)
}

pub async fn get_json(client: &Client, url: &str, headers: HeaderMap) -> Result<Value, SyncError> {
    let text = get_text(client, url, headers).await?;
    serde_json::from_str(&text)
        .map_err(|_| SyncError::error(format!("上游返回的不是有效 JSON：{}", host(url))))
}

pub async fn post_json(
    client: &Client,
    url: &str,
    headers: HeaderMap,
    body: Value,
) -> Result<Value, SyncError> {
    let resp = client
        .post(url)
        .headers(headers)
        .json(&body)
        .send()
        .await
        .map_err(|e| SyncError::error(format!("网络请求失败：{e}")))?;
    let status = resp.status();
    let text = resp
        .text()
        .await
        .map_err(|e| SyncError::error(format!("读取上游响应失败：{e}")))?;
    if !status.is_success() {
        let hint = if status.as_u16() == 403 {
            "（可能触发 Cloudflare / 登录校验）"
        } else {
            ""
        };
        let operation = body
            .get("operationName")
            .and_then(Value::as_str)
            .unwrap_or("GraphQL");
        let detail = text
            .chars()
            .filter(|c| !c.is_control())
            .take(240)
            .collect::<String>();
        return Err(SyncError::error(format!(
            "{operation} HTTP {}：{}{} · {}",
            status.as_u16(),
            host(url),
            hint,
            detail
        )));
    }
    let value: Value = serde_json::from_str(&text)
        .map_err(|_| SyncError::error(format!("上游返回的不是有效 JSON：{}", host(url))))?;
    if let Some(errors) = value.get("errors").and_then(Value::as_array) {
        let message = errors
            .iter()
            .filter_map(|e| e.get("message").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("; ");
        if !message.is_empty() {
            return Err(SyncError::error(format!(
                "{} GraphQL：{}",
                host(url),
                message
            )));
        }
    }
    Ok(value)
}

pub fn host(url: &str) -> &str {
    url.split("//")
        .nth(1)
        .and_then(|x| x.split('/').next())
        .unwrap_or(url)
}

pub async fn polite_sleep(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

pub fn now_epoch() -> i64 {
    chrono::Utc::now().timestamp()
}
