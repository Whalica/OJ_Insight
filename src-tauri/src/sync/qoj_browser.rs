use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use serde::Deserialize;
use serde_json::{json, Value};
use tauri_plugin_opener::OpenerExt;
use tungstenite::{connect, stream::MaybeTlsStream, Message};

use super::{normalize_qoj_cookie, qoj_cookie};
use crate::models::SyncError;

const LOGIN_PAGE: &str = "https://qoj.ac/login";
const CHROME_START_TIMEOUT: Duration = Duration::from_secs(15);
const PAGE_TIMEOUT: Duration = Duration::from_secs(30);
const CHALLENGE_WAIT: Duration = Duration::from_secs(2);

/// Open the official QOJ login page with the operating system's default browser.
#[tauri::command]
pub(crate) async fn open_qoj_login(app: tauri::AppHandle) -> Result<(), String> {
    app.opener()
        .open_url(LOGIN_PAGE, None::<&str>)
        .map_err(|_| "无法用系统默认浏览器打开 QOJ 登录页。".to_string())
}

/// Read the QOJ session cookies kept by local Chrome, verify them against the
/// selected account, and return a normalized Cookie header for the settings form.
#[tauri::command]
pub(crate) async fn import_qoj_cookie(account: String) -> Result<String, String> {
    read_and_verify_qoj_cookie(&account).await
}

pub(crate) async fn read_and_verify_qoj_cookie(account: &str) -> Result<String, String> {
    let account = account.trim();
    if account.is_empty() {
        return Err("请先填写 QOJ 用户名。".into());
    }
    let cookie = tokio::task::spawn_blocking(qoj_cookie::login_cookie)
        .await
        .map_err(|_| "读取本机 Chrome 登录数据失败。".to_string())??;
    let mut reader = BrowserReader::new(&cookie, account).map_err(|error| error.message)?;
    let url = super::qoj::submission_url(account, 1);
    let html = reader.read(&url).await.map_err(|error| error.message)?;
    super::qoj::parse_submission_table(&html, account, 1, None).map_err(|error| error.message)?;
    Ok(cookie)
}

fn official_url(address: &str) -> Result<String, String> {
    let url = reqwest::Url::parse(address).map_err(|_| "无效的 QOJ 地址".to_string())?;
    if url.scheme() != "https"
        || url.host_str() != Some("qoj.ac")
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("无效的 QOJ 地址".into());
    }
    Ok(url.to_string())
}

/// Reads sanitized QOJ pages in a short-lived headless Chrome instance.
///
/// Login still happens in the user's own browser; this reader only replays the
/// selected account's QOJ session cookies. It is used when QOJ's Cloudflare
/// protection rejects a plain HTTP request, because clearance is tied to the
/// browser's TLS fingerprint.
pub(crate) struct BrowserReader {
    account: String,
    cookie: String,
    session: Arc<Mutex<Option<Chrome>>>,
}

impl BrowserReader {
    pub(crate) fn new(cookie: &str, account: &str) -> Result<Self, SyncError> {
        let account = account.trim();
        if account.is_empty() {
            return Err(SyncError::auth("QOJ 用户名为空"));
        }
        let cookie = normalize_qoj_cookie(cookie)
            .map_err(|message| SyncError::auth(format!("{message}。请重新读取浏览器 Cookie。")))?;
        Ok(Self {
            account: account.to_string(),
            cookie,
            session: Arc::new(Mutex::new(None)),
        })
    }

    pub(crate) async fn read(&mut self, address: &str) -> Result<String, SyncError> {
        let url = official_url(address).map_err(SyncError::error)?;
        let account = self.account.clone();
        let cookie = self.cookie.clone();
        let session = Arc::clone(&self.session);
        tokio::task::spawn_blocking(move || {
            let mut guard = session
                .lock()
                .map_err(|_| SyncError::error("QOJ 浏览器会话异常"))?;
            if guard.is_none() {
                *guard = Some(Chrome::launch(&cookie).map_err(SyncError::error)?);
            }
            guard.as_mut().unwrap().read(&url, &account)
        })
        .await
        .map_err(|_| SyncError::error("QOJ 浏览器任务被中断，请重试"))?
    }
}

#[derive(Deserialize)]
struct Page {
    owner: String,
    html: String,
    #[serde(default)]
    challenge: bool,
    #[serde(default)]
    login: bool,
}

fn cleanup_profile(profile: &Path) {
    for _ in 0..20 {
        match fs::remove_dir_all(profile) {
            Ok(()) => return,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return,
            Err(_) => {}
        }
        thread::sleep(Duration::from_millis(100));
    }
}

fn chrome_executable() -> Option<PathBuf> {
    if let Some(override_path) = std::env::var_os("OJ_INSIGHT_CHROME") {
        let path = PathBuf::from(override_path);
        if path.is_file() {
            return Some(path);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let mut candidates = vec![PathBuf::from(
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
        )];
        if let Some(home) = std::env::var_os("HOME") {
            candidates.push(
                PathBuf::from(home)
                    .join("Applications/Google Chrome.app/Contents/MacOS/Google Chrome"),
            );
        }
        candidates.extend([
            PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"),
            PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"),
            PathBuf::from("/Applications/Brave Browser.app/Contents/MacOS/Brave Browser"),
        ]);
        return candidates.into_iter().find(|path| path.is_file());
    }
    #[cfg(target_os = "windows")]
    {
        let mut candidates = Vec::new();
        for variable in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
            let Some(base) = std::env::var_os(variable) else {
                continue;
            };
            let base = PathBuf::from(base);
            candidates.push(base.join("Google\\Chrome\\Application\\chrome.exe"));
            candidates.push(base.join("Microsoft\\Edge\\Application\\msedge.exe"));
        }
        return candidates.into_iter().find(|path| path.is_file());
    }
    #[cfg(target_os = "linux")]
    {
        let path = std::env::var_os("PATH")?;
        for name in [
            "google-chrome",
            "google-chrome-stable",
            "chromium",
            "chromium-browser",
            "microsoft-edge",
        ] {
            for directory in std::env::split_paths(&path) {
                let candidate = directory.join(name);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
        return None;
    }
    #[allow(unreachable_code)]
    None
}

fn decode_chunked(body: &[u8]) -> Result<Vec<u8>, String> {
    let mut rest = body;
    let mut output = Vec::new();
    loop {
        let line_end = rest
            .windows(2)
            .position(|window| window == b"\r\n")
            .ok_or_else(|| "Chrome 调试端口返回了不完整的数据".to_string())?;
        let size_text = std::str::from_utf8(&rest[..line_end])
            .map_err(|_| "Chrome 调试端口返回了无效的数据".to_string())?;
        let size_text = size_text.split(';').next().unwrap_or("").trim();
        let size = usize::from_str_radix(size_text, 16)
            .map_err(|_| "Chrome 调试端口返回了无效的数据".to_string())?;
        rest = &rest[line_end + 2..];
        if size == 0 {
            break;
        }
        if rest.len() < size + 2 {
            return Err("Chrome 调试端口返回了不完整的数据".into());
        }
        output.extend_from_slice(&rest[..size]);
        rest = &rest[size + 2..];
    }
    Ok(output)
}

fn read_devtools_targets(port: u16) -> Result<Value, String> {
    let address = SocketAddr::from(([127, 0, 0, 1], port));
    let mut stream = TcpStream::connect_timeout(&address, Duration::from_secs(2))
        .map_err(|_| "无法连接 Chrome 调试端口".to_string())?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(3)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(3)));
    write!(
        stream,
        "GET /json/list HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n"
    )
    .map_err(|_| "无法连接 Chrome 调试端口".to_string())?;
    let mut reader = BufReader::new(stream);
    let mut status = String::new();
    reader
        .read_line(&mut status)
        .map_err(|_| "无法读取 Chrome 调试端口".to_string())?;
    if !status.starts_with("HTTP/1.1 200") {
        return Err("Chrome 调试端口返回了无效的数据".into());
    }
    let mut content_length: Option<usize> = None;
    let mut chunked = false;
    loop {
        let mut line = String::new();
        reader
            .read_line(&mut line)
            .map_err(|_| "无法读取 Chrome 调试端口".to_string())?;
        if line == "\r\n" || line.is_empty() {
            break;
        }
        let lower = line.to_ascii_lowercase();
        if let Some(value) = lower.strip_prefix("content-length:") {
            content_length = value.trim().parse::<usize>().ok();
        } else if let Some(value) = lower.strip_prefix("transfer-encoding:") {
            chunked = value.contains("chunked");
        }
    }
    let mut body = Vec::new();
    if let Some(length) = content_length {
        body.resize(length, 0);
        reader
            .read_exact(&mut body)
            .map_err(|_| "无法读取 Chrome 调试端口".to_string())?;
    } else {
        reader
            .read_to_end(&mut body)
            .map_err(|_| "无法读取 Chrome 调试端口".to_string())?;
    }
    let body = if chunked {
        decode_chunked(&body)?
    } else {
        body
    };
    serde_json::from_slice(&body).map_err(|_| "Chrome 调试端口返回了无效的数据".to_string())
}

fn page_websocket_url(port: u16) -> Result<String, String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        let last_error = match read_devtools_targets(port) {
            Ok(targets) => {
                if let Some(url) = targets
                    .as_array()
                    .and_then(|items| items.iter().find(|item| item["type"] == "page"))
                    .and_then(|item| item["webSocketDebuggerUrl"].as_str())
                {
                    return Ok(url.to_string());
                }
                "Chrome 尚未准备好页面".to_string()
            }
            Err(error) => error,
        };
        if Instant::now() >= deadline {
            return Err(last_error);
        }
        thread::sleep(Duration::from_millis(120));
    }
}

struct Chrome {
    child: Child,
    ws: tungstenite::WebSocket<MaybeTlsStream<TcpStream>>,
    profile: PathBuf,
    next_id: u64,
    cookie_header: String,
}

impl Chrome {
    fn launch(cookie_header: &str) -> Result<Self, String> {
        let executable = chrome_executable().ok_or_else(|| {
            "未找到本机 Chrome，无法读取 QOJ 页面。请安装 Chrome 后重试。".to_string()
        })?;
        static NEXT_PROFILE: AtomicUsize = AtomicUsize::new(0);
        let profile = std::env::temp_dir().join(format!(
            "oji-qoj-browser-{}-{}",
            std::process::id(),
            NEXT_PROFILE.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&profile).map_err(|_| "无法创建 QOJ 浏览器临时目录".to_string())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&profile, fs::Permissions::from_mode(0o700));
        }
        let mut child = Command::new(&executable)
            .arg("--headless=new")
            .arg("--remote-debugging-port=0")
            .arg(format!("--user-data-dir={}", profile.display()))
            .args([
                "--no-first-run",
                "--no-default-browser-check",
                "--disable-gpu",
                "--disable-extensions",
                "--disable-background-networking",
                "--disable-sync",
                "--metrics-recording-only",
                "--mute-audio",
                "--hide-scrollbars",
                "--window-size=1280,900",
                "about:blank",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "无法启动本机 Chrome 读取 QOJ 页面。".to_string())?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| "无法读取 Chrome 启动信息。".to_string())?;
        let (sender, receiver) = mpsc::channel::<String>();
        thread::spawn(move || {
            let mut reader = BufReader::new(stderr);
            let mut line = String::new();
            let mut reported = false;
            while reader
                .read_line(&mut line)
                .map(|read| read > 0)
                .unwrap_or(false)
            {
                if !reported {
                    if let Some(url) = line.trim().strip_prefix("DevTools listening on ") {
                        let _ = sender.send(url.to_string());
                        reported = true;
                    }
                }
                line.clear();
            }
        });
        let websocket = (|| -> Result<_, String> {
            let browser_url = receiver
                .recv_timeout(CHROME_START_TIMEOUT)
                .map_err(|_| "Chrome 启动超时，无法读取 QOJ 页面。".to_string())?;
            let port = reqwest::Url::parse(&browser_url)
                .ok()
                .and_then(|url| url.port())
                .ok_or_else(|| "Chrome 调试端口格式无效。".to_string())?;
            let page_url = page_websocket_url(port)?;
            let (mut ws, _) = connect(page_url.as_str())
                .map_err(|_| "无法连接 Chrome 页面调试端口。".to_string())?;
            if let MaybeTlsStream::Plain(stream) = ws.get_mut() {
                let _ = stream.set_read_timeout(Some(Duration::from_secs(25)));
                let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
            }
            Ok(ws)
        })();
        match websocket {
            Ok(ws) => {
                let mut chrome = Self {
                    child,
                    ws,
                    profile,
                    next_id: 0,
                    cookie_header: String::new(),
                };
                chrome.prepare(cookie_header)?;
                Ok(chrome)
            }
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                cleanup_profile(&profile);
                Err(error)
            }
        }
    }

    fn call(&mut self, method: &str, params: Value) -> Result<Value, String> {
        self.next_id += 1;
        let id = self.next_id;
        let request = json!({ "id": id, "method": method, "params": params });
        self.ws
            .send(Message::Text(request.to_string().into()))
            .map_err(|_| "Chrome 调试连接已断开。".to_string())?;
        loop {
            match self.ws.read() {
                Ok(Message::Text(text)) => {
                    let Ok(message) = serde_json::from_str::<Value>(text.as_ref()) else {
                        continue;
                    };
                    if message.get("id").and_then(Value::as_u64) != Some(id) {
                        continue;
                    }
                    if let Some(error) = message.get("error") {
                        let detail = error
                            .get("message")
                            .and_then(Value::as_str)
                            .unwrap_or("未知错误");
                        return Err(format!("Chrome 调试命令 {method} 失败：{detail}"));
                    }
                    return Ok(message.get("result").cloned().unwrap_or(Value::Null));
                }
                Ok(Message::Ping(payload)) => {
                    let _ = self.ws.send(Message::Pong(payload));
                }
                Ok(Message::Close(_)) => return Err("Chrome 已关闭调试连接。".to_string()),
                Ok(_) => {}
                Err(_) => return Err("等待 Chrome 响应失败。".to_string()),
            }
        }
    }

    fn prepare(&mut self, cookie_header: &str) -> Result<(), String> {
        self.cookie_header = cookie_header.to_string();
        self.call("Page.enable", json!({}))?;
        self.call("Network.enable", json!({}))?;
        let user_agent = self
            .call("Runtime.evaluate", json!({ "expression": "navigator.userAgent", "returnByValue": true }))
            .ok()
            .and_then(|value| value.pointer("/result/value").and_then(Value::as_str).map(str::to_string))
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36".into())
            .replace("HeadlessChrome/", "Chrome/");
        self.call(
            "Network.setUserAgentOverride",
            json!({ "userAgent": user_agent, "acceptLanguage": "zh-CN,zh;q=0.9,en;q=0.8" }),
        )?;
        self.seed_cookies()
    }

    fn seed_cookies(&mut self) -> Result<(), String> {
        let header = self.cookie_header.clone();
        for pair in header.split(';') {
            let Some((name, value)) = pair.trim().split_once('=') else {
                continue;
            };
            let name = name.trim();
            let value = value.trim();
            // Cloudflare clearance is browser- and fingerprint-bound. The login
            // cookies are what this short-lived reader replays; clearance is
            // obtained by Chrome itself from a fresh cookie jar on every page.
            if name == "cf_clearance" || name.starts_with("__cf") || name.starts_with("cf_") {
                continue;
            }
            let result = self.call(
                "Network.setCookie",
                json!({
                    "name": name,
                    "value": value,
                    "url": "https://qoj.ac/",
                    "path": "/",
                    "secure": true,
                    "httpOnly": true,
                    "sameSite": "Lax",
                }),
            )?;
            if result.get("success") == Some(&Value::Bool(false)) {
                return Err(format!("Chrome 拒绝了 QOJ 登录 Cookie：{name}"));
            }
        }
        Ok(())
    }

    fn reset_cookies(&mut self) -> Result<(), String> {
        self.call("Network.clearBrowserCookies", json!({}))?;
        self.seed_cookies()
    }

    fn remember_login_cookies(&mut self) {
        let Ok(result) = self.call("Network.getCookies", json!({ "urls": ["https://qoj.ac/"] }))
        else {
            return;
        };
        let mut cookies = std::collections::BTreeMap::new();
        for cookie in result
            .get("cookies")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            let (Some(name), Some(value)) = (
                cookie.get("name").and_then(Value::as_str),
                cookie.get("value").and_then(Value::as_str),
            ) else {
                continue;
            };
            if qoj_cookie::is_login_cookie(name) && !value.is_empty() {
                cookies.insert(name.to_string(), value.to_string());
            }
        }
        if cookies.is_empty() {
            return;
        }
        let header = cookies
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join("; ");
        if let Ok(header) = normalize_qoj_cookie(&header) {
            self.cookie_header = header;
        }
    }

    fn evaluate_page(&mut self, script: &str) -> Result<Option<Page>, String> {
        let result = self.call(
            "Runtime.evaluate",
            json!({ "expression": script, "returnByValue": true, "awaitPromise": false }),
        )?;
        if result.get("exceptionDetails").is_some() {
            return Ok(None);
        }
        let Some(value) = result.pointer("/result/value") else {
            return Ok(None);
        };
        if value.is_null() {
            return Ok(None);
        }
        serde_json::from_value::<Page>(value.clone())
            .map(Some)
            .map_err(|_| "QOJ 页面结构无法识别。".to_string())
    }

    fn read(&mut self, url: &str, account: &str) -> Result<String, SyncError> {
        // QOJ's Cloudflare protection can reject a stale clearance cookie in
        // headless Chrome, and occasionally presents a managed challenge even
        // with valid login cookies. Every page starts with a fresh cookie jar
        // holding only the account's login cookies. A persistent challenge is
        // retried once with a new jar and a short pause before giving up.
        let script = format!(
            "({})({})",
            include_str!("qoj_page.js"),
            serde_json::to_string(url).unwrap()
        );
        let challenge_error = || {
            SyncError::error("QOJ 触发了 Cloudflare 验证，后台 Chrome 未能自动通过。请先在 Chrome 中打开 qoj.ac 后重试。")
        };
        for attempt in 0..3 {
            self.reset_cookies().map_err(SyncError::error)?;
            let navigation = self
                .call("Page.navigate", json!({ "url": url }))
                .map_err(|error| SyncError::error(format!("打开 QOJ 页面失败：{error}")))?;
            if let Some(error) = navigation.get("errorText").and_then(Value::as_str) {
                if !error.is_empty() && error != "net::ERR_ABORTED" {
                    return Err(SyncError::error(
                        "无法在 Chrome 中打开 QOJ 页面，请检查网络后重试。",
                    ));
                }
            }
            let started = Instant::now();
            let deadline = started + PAGE_TIMEOUT;
            let mut challenge_since: Option<Instant> = None;
            let mut consecutive_errors = 0u32;
            loop {
                if Instant::now() >= deadline {
                    return Err(SyncError::error(
                        "读取 QOJ 页面超时，请检查 Chrome 能否正常访问 qoj.ac 后重试。",
                    ));
                }
                match self.evaluate_page(&script) {
                    Ok(Some(page)) => {
                        consecutive_errors = 0;
                        if page.challenge {
                            let since = *challenge_since.get_or_insert_with(Instant::now);
                            if since.elapsed() >= CHALLENGE_WAIT {
                                if attempt == 2 {
                                    return Err(challenge_error());
                                }
                                break;
                            }
                        } else if page.login {
                            return Err(SyncError::auth(
                                "QOJ 登录已失效，请重新读取 Chrome 登录 Cookie 并保存账号。",
                            ));
                        } else if page.owner.is_empty() {
                            if started.elapsed() >= Duration::from_secs(3) {
                                return Err(SyncError::auth("未能确认 QOJ 当前登录账号，请重新读取 Chrome 登录 Cookie 并保存账号。"));
                            }
                        } else if !page.owner.eq_ignore_ascii_case(account) {
                            return Err(SyncError::auth("当前 QOJ 登录账号与所选用户名不一致，请在 Chrome 中切换账号后重新读取 Cookie。"));
                        } else {
                            self.remember_login_cookies();
                            return Ok(page.html);
                        }
                    }
                    Ok(None) => {
                        consecutive_errors = 0;
                    }
                    Err(error) => {
                        consecutive_errors += 1;
                        if consecutive_errors >= 25 {
                            return Err(SyncError::error(format!("读取 QOJ 页面失败：{error}")));
                        }
                    }
                }
                thread::sleep(Duration::from_millis(180));
            }
            thread::sleep(Duration::from_millis(350 * (attempt + 1)));
        }
        Err(challenge_error())
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        // Ask Chrome to shut down cleanly so its child processes release the
        // temporary profile before it is removed. Fall back to a kill after 2s.
        let _ = self.ws.send(Message::Text(
            json!({ "id": 0, "method": "Browser.close" })
                .to_string()
                .into(),
        ));
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) => break,
                _ if Instant::now() >= deadline => {
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break;
                }
                _ => thread::sleep(Duration::from_millis(30)),
            }
        }
        cleanup_profile(&self.profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_reader_only_accepts_official_qoj_urls() {
        for url in [
            "https://qoj.ac/",
            "https://qoj.ac/submissions?submitter=sample&page=1",
            "https://qoj.ac/user/profile/sample",
        ] {
            assert!(official_url(url).is_ok(), "{url}");
        }
        for url in [
            "http://qoj.ac/",
            "https://qoj.ac.example.org/",
            "https://qoj.ac:444/",
            "https://user@qoj.ac/",
            "https://example.org/",
        ] {
            assert!(official_url(url).is_err(), "{url}");
        }
    }

    #[test]
    fn decodes_chunked_devtools_responses() {
        assert_eq!(
            decode_chunked(b"4\r\nWiki\r\n5\r\npedia\r\n0\r\n\r\n").unwrap(),
            b"Wikipedia"
        );
        assert!(decode_chunked(b"zz\r\n").is_err());
    }

    /// Exercises the headless-Chrome fallback end to end, including pagination
    /// and Cloudflare clearance cleanup between pages.
    #[test]
    #[ignore = "requires a logged-in QOJ session in local Chrome, Chrome, and network access"]
    fn qoj_live_chrome_reader_paginates_the_selected_account() {
        let account = std::env::var("OJ_INSIGHT_QOJ_ACCOUNT")
            .expect("set OJ_INSIGHT_QOJ_ACCOUNT to the QOJ handle logged in at Chrome");
        let cookie = qoj_cookie::login_cookie().expect("read local Chrome QOJ cookies");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let started = Instant::now();
        let (rows, problems, pages) = runtime.block_on(async {
            let mut reader = BrowserReader::new(&cookie, &account).unwrap();
            let mut ids = std::collections::HashSet::new();
            let mut problems = std::collections::HashSet::new();
            let mut pages = 0;
            for page in 1..=20 {
                let url = super::super::qoj::submission_url(&account, page);
                let html = reader
                    .read(&url)
                    .await
                    .expect("read QOJ submissions through Chrome");
                let data = super::super::qoj::parse_submission_table(&html, &account, page, None)
                    .expect("parse QOJ submissions");
                pages = page;
                for row in &data.rows {
                    if ids.insert(row.submission.submission_id.clone()) {
                        problems.insert(row.submission.problem_key.clone());
                    }
                }
                if !data.more {
                    break;
                }
            }
            (ids.len(), problems.len(), pages)
        });
        eprintln!(
            "live QOJ Chrome reader account={account} accepted_submissions={rows} unique_problems={problems} pages={pages} elapsed_ms={}",
            started.elapsed().as_millis()
        );
        if let Ok(expected) = std::env::var("OJ_INSIGHT_QOJ_EXPECTED_ACCEPTED") {
            assert_eq!(rows.to_string(), expected, "accepted submission count");
        }
        if let Ok(expected) = std::env::var("OJ_INSIGHT_QOJ_EXPECTED_UNIQUE") {
            assert_eq!(
                problems.to_string(),
                expected,
                "unique solved problem count"
            );
        }
        assert!(rows > 0 && problems > 0);
    }
}
