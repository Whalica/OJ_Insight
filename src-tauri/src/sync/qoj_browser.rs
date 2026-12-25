use crate::{app::state::AppState, models::SyncError};
use std::{
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const SIGN_IN: &str = "请在设置的 QOJ 卡片中点击「应用内登录」，登录后再检查账号。";
const LOGIN: &str = "qoj-login";

fn official(url: &Url) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some("qoj.ac")
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn window(app: &AppHandle, label: &str, url: Url, visible: bool) -> Result<WebviewWindow, String> {
    let profile = app.state::<AppState>().webview_dir.join("qoj");
    std::fs::create_dir_all(&profile).map_err(|_| "无法创建 QOJ 浏览器目录")?;
    WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .title("QOJ · https://qoj.ac")
        .inner_size(1024., 760.)
        .data_directory(profile)
        .visible(visible)
        .focused(visible)
        .on_navigation(official)
        .on_new_window(|_, _| tauri::webview::NewWindowResponse::Deny)
        .build()
        .map_err(|_| "无法打开 QOJ 窗口".into())
}

#[tauri::command]
pub(crate) async fn open_qoj_login(app: AppHandle) -> Result<(), String> {
    if let Some(view) = app.get_webview_window(LOGIN) {
        view.show()
            .and_then(|_| view.set_focus())
            .map_err(|e| e.to_string())?;
    } else {
        window(&app, LOGIN, Url::parse("https://qoj.ac/").unwrap(), true)?;
    }
    Ok(())
}

#[tauri::command]
pub(crate) async fn check_qoj_login(app: AppHandle, account: String) -> Result<(), String> {
    let account = account.trim();
    if account.is_empty() {
        return Err("请先填写 QOJ 用户名。".into());
    }
    let mut reader = Reader::new(Some(&app), account).map_err(|e| e.message)?;
    let html = reader
        .read(&super::qoj::submission_url(account, 1))
        .await
        .map_err(|e| e.message)?;
    super::qoj::parse_submission_table(&html, account, 1, None).map_err(|e| e.message)?;
    Ok(())
}

// Keep authentication entirely in the system webview. No IPC permissions are
// granted to the website. Only read the requested results, never the login form.
pub(crate) struct Reader<'a> {
    app: &'a AppHandle,
    account: &'a str,
    view: Option<WebviewWindow>,
}
impl Drop for Reader<'_> {
    fn drop(&mut self) {
        if let Some(view) = self.view.take() {
            let _ = view.destroy();
        }
    }
}
impl<'a> Reader<'a> {
    pub(crate) fn new(app: Option<&'a AppHandle>, account: &'a str) -> Result<Self, SyncError> {
        let app = app.ok_or_else(|| SyncError::auth(SIGN_IN))?;
        if !app.state::<AppState>().webview_dir.join("qoj").is_dir() {
            return Err(SyncError::auth(SIGN_IN));
        }
        Ok(Self {
            app,
            account,
            view: None,
        })
    }
    pub(crate) async fn read(&mut self, address: &str) -> Result<String, SyncError> {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let url = Url::parse(address)
            .ok()
            .filter(official)
            .ok_or_else(|| SyncError::error("无效的 QOJ 地址"))?;
        let failure =
            || SyncError::error("未能读取 QOJ 页面。请在应用内登录窗口确认网站可访问，再重试。");
        if let Some(view) = &self.view {
            view.navigate(url.clone()).map_err(|_| failure())?;
        } else {
            let label = format!("qoj-read-{}", NEXT.fetch_add(1, Ordering::Relaxed));
            self.view =
                Some(window(self.app, &label, url.clone(), false).map_err(SyncError::error)?);
        }
        let view = self.view.as_ref().unwrap();
        let script = format!(
            "({})({})",
            include_str!("qoj_page.js"),
            serde_json::to_string(url.as_str()).unwrap()
        );
        tokio::time::timeout(Duration::from_secs(25), async {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let (send, mut receive) = tokio::sync::mpsc::channel(1);
                view.eval_with_callback(script.clone(), move |data| {
                    let _ = send.try_send(data);
                })
                .map_err(|_| failure())?;
                let raw = receive.recv().await.ok_or_else(failure)?;
                if let Ok(Some(page)) = serde_json::from_str::<Option<Page>>(&raw) {
                    return page.checked(self.account);
                }
            }
        })
        .await
        .map_err(|_| failure())?
    }
}

#[derive(serde::Deserialize)]
struct Page {
    owner: String,
    html: String,
}
impl Page {
    fn checked(self, account: &str) -> Result<String, SyncError> {
        if self.owner.is_empty() {
            return Err(SyncError::auth(SIGN_IN));
        }
        if !self.owner.eq_ignore_ascii_case(account) {
            return Err(SyncError::auth(
                "应用内登录账号与所选 QOJ 用户名不一致，请切换账号。",
            ));
        }
        Ok(self.html)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_official_origin_and_selected_user() {
        assert!(official(&Url::parse("https://qoj.ac/contest/7").unwrap()));
        for url in [
            "http://qoj.ac/",
            "https://qoj.ac.example.org/",
            "https://qoj.ac:444/",
            "https://user@qoj.ac/",
        ] {
            assert!(!official(&Url::parse(url).unwrap()));
        }
        for owner in ["", "someone"] {
            let page = Page {
                owner: owner.into(),
                html: "data".into(),
            };
            assert_eq!(page.checked("sample").unwrap_err().status, "auth_required");
        }
        assert_eq!(
            Page {
                owner: "Sample".into(),
                html: "data".into()
            }
            .checked("sample")
            .unwrap(),
            "data"
        );
    }
}
