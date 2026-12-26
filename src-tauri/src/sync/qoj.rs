use std::{collections::HashSet, sync::OnceLock};

use regex::Regex;
use reqwest::Client;
use scraper::{ElementRef, Html, Selector};

use super::{
    browser_headers, get_text, normalize_qoj_cookie, now_epoch, polite_sleep, with_cookie,
};
use crate::models::{AccountConfig, RatingPoint, RemoteData, Submission, SyncError};

#[cfg(test)]
pub(crate) static FORCE_BROWSER: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

pub(crate) struct Pages<'a> {
    client: &'a Client,
    account: String,
    cookie: String,
    browser: Option<super::qoj_browser::BrowserReader>,
    use_browser: bool,
}

impl<'a> Pages<'a> {
    pub(crate) fn new(client: &'a Client, secret: &str, account: &str) -> Result<Self, SyncError> {
        if secret.trim().is_empty() {
            return Err(SyncError::auth(
                "QOJ Cookie 为空。请在「设置 → 账号设置 → QOJ」打开浏览器登录，再读取浏览器 Cookie 并保存账号。",
            ));
        }
        let cookie = normalize_qoj_cookie(secret).map_err(SyncError::auth)?;
        Ok(Self {
            client,
            account: account.trim().to_string(),
            cookie,
            browser: None,
            use_browser: false,
        })
    }

    pub(crate) async fn read(&mut self, url: &str) -> Result<String, SyncError> {
        #[cfg(test)]
        let force_browser = FORCE_BROWSER.load(std::sync::atomic::Ordering::SeqCst);
        #[cfg(not(test))]
        let force_browser = false;
        if !self.use_browser && !force_browser {
            match get_text(
                self.client,
                url,
                with_cookie(browser_headers(), &self.cookie),
            )
            .await
            {
                Ok(html) => {
                    if looks_like_challenge(&html) {
                        self.use_browser = true;
                    } else {
                        return Ok(html);
                    }
                }
                // QOJ sits behind Cloudflare. A cookie-only HTTP request can be
                // challenged even when its session cookies are valid, because
                // clearance is bound to the browser's TLS/HTTP2 fingerprint.
                Err(error)
                    if error.message.contains("HTTP 403") || error.message.contains("HTTP 503") =>
                {
                    self.use_browser = true;
                }
                Err(error) => return Err(error),
            }
        }
        if self.browser.is_none() {
            self.browser = Some(super::qoj_browser::BrowserReader::new(
                &self.cookie,
                &self.account,
            )?);
        }
        self.browser.as_mut().unwrap().read(url).await
    }
}

pub async fn fetch(
    client: &Client,
    account: &AccountConfig,
    full: bool,
    cursor: i64,
) -> Result<RemoteData, SyncError> {
    let user = account.account.trim();
    if user.is_empty() {
        return Err(SyncError::error("QOJ 用户名为空"));
    }
    let mut pages = Pages::new(client, &account.secret, user)?;
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let cutoff = if full {
        0
    } else {
        cursor.saturating_sub(48 * 3600)
    };
    let mut max_seen = cursor;
    for page in 1..=5000 {
        let result = submissions(&mut pages, user, page).await?;
        if result.rows.is_empty() {
            break;
        }
        if !result.rows.iter().all(QojRow::accepted) {
            return Err(SyncError::error(
                "QOJ 未返回可确认的满分记录，已保留原有数据。",
            ));
        }
        let before = seen.len();
        let mut reached_old = false;
        for row in result.rows {
            let s = row.submission;
            if !seen.insert(s.submission_id.clone()) {
                continue;
            }
            max_seen = max_seen.max(s.epoch_second);
            if !full && s.epoch_second <= cutoff {
                reached_old = true;
                continue;
            }
            out.push(s);
        }
        if seen.len() == before || (page == 5000 && result.more && !reached_old) {
            return Err(SyncError::error("QOJ 分页未完成，已保留原有数据。"));
        }
        if reached_old || !result.more {
            break;
        }
        polite_sleep(350).await;
    }
    let ratings = fetch_current_rating(&mut pages, user).await.ok();
    let empty = seen.is_empty();
    Ok(RemoteData {
        platform: "qoj".into(),
        account: user.into(),
        display_name: None,
        solved_count: empty.then_some(0),
        submissions: out,
        aggregates: vec![],
        difficulty: Some(vec![]),
        knowledge: None,
        solved_inventory: None,
        ratings,
        activity_only: false,
        notes: vec![if empty {
            "QOJ 已登录，当前筛选下没有 AC 提交".into()
        } else {
            "已核对 QOJ 提交列表".into()
        }],
        cursor_epoch: max_seen.max(now_epoch().saturating_sub(48 * 3600)),
        replace_submissions: full,
        replace_aggregates: full,
    })
}

async fn fetch_current_rating(
    pages: &mut Pages<'_>,
    user: &str,
) -> Result<Vec<RatingPoint>, SyncError> {
    let url = format!("https://qoj.ac/user/profile/{}", urlencoding::encode(user));
    let html = pages.read(&url).await?;
    if looks_like_login(&html) {
        return Err(SyncError::auth("QOJ 登录状态已失效，暂时无法读取 Rating"));
    }
    let rating =
        parse_current_rating(&html).ok_or_else(|| SyncError::error("QOJ 个人页未找到 Rating"))?;
    Ok(vec![RatingPoint {
        contest_id: "current".into(),
        contest_name: "QOJ 当前 Rating".into(),
        epoch_second: now_epoch(),
        old_rating: rating,
        new_rating: rating,
        rank: None,
    }])
}

fn parse_current_rating(html: &str) -> Option<i64> {
    let document = Html::parse_document(html);
    let texts = document
        .root_element()
        .text()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .collect::<Vec<_>>();
    texts.iter().enumerate().find_map(|(index, value)| {
        if !value.eq_ignore_ascii_case("rating") && *value != "积分" {
            return None;
        }
        texts
            .iter()
            .skip(index + 1)
            .take(4)
            .find_map(|candidate| candidate.replace(',', "").parse::<i64>().ok())
    })
}

pub(crate) fn looks_like_login(html: &str) -> bool {
    let low = html.to_ascii_lowercase();
    low.contains("<title>login - qoj")
        || low.contains("<title>登录 - qoj")
        || ((low.contains("name=\"password\"") || low.contains("name='password'"))
            && (low.contains("login") || html.contains("登录")))
        || low.contains("must now be logged in to view submissions")
}

pub(crate) fn looks_like_challenge(html: &str) -> bool {
    let low = html.to_ascii_lowercase();
    low.contains("<title>just a moment")
        || html.contains("<title>请稍候")
        || low.contains("cf-mitigated")
        || (low.contains("enable javascript and cookies to continue") && low.contains("cloudflare"))
}

pub(crate) struct QojRow {
    pub submission: Submission,
    pub verdict: String,
    pub score: Option<f64>,
    pub relative_seconds: Option<i64>,
    pub time_ms: Option<i64>,
    pub memory_bytes: Option<i64>,
}

impl QojRow {
    pub fn accepted(&self) -> bool {
        self.score == Some(100.0)
            || self.verdict.eq_ignore_ascii_case("accepted")
            || self.verdict.eq_ignore_ascii_case("ac")
            || matches!(self.verdict.as_str(), "通过" | "答案正确")
    }
}

pub(crate) struct SubmissionPage {
    pub rows: Vec<QojRow>,
    pub more: bool,
}

pub(crate) fn submission_url(user: &str, page: usize) -> String {
    format!(
        "https://qoj.ac/submissions?submitter={}&min_score=100&max_score=100&page={page}",
        urlencoding::encode(user)
    )
}

async fn submissions(
    pages: &mut Pages<'_>,
    user: &str,
    page: usize,
) -> Result<SubmissionPage, SyncError> {
    let url = submission_url(user, page);
    let html = pages.read(&url)
        .await
        .map_err(|e| {
            if e.message.contains("HTTP 403") {
                SyncError::error("QOJ 拒绝了请求（HTTP 403）。请先在浏览器确认提交页可访问，稍后再试。已有记录已保留。")
            } else if e.message.contains("HTTP 401") {
                SyncError::auth("QOJ 登录已失效，请在设置的 QOJ 卡片中重新读取浏览器 Cookie 并保存账号。")
            } else {
                e
            }
        })?;
    parse_page(&html, user, page)
}

fn cell_text(element: ElementRef<'_>) -> String {
    element
        .text()
        .flat_map(str::split_whitespace)
        .collect::<Vec<_>>()
        .join(" ")
}

fn parse_page(html: &str, user: &str, page: usize) -> Result<SubmissionPage, SyncError> {
    parse_submission_table(html, user, page, None)
}

fn elapsed_seconds(text: &str) -> Option<i64> {
    let mut parts = text.trim().split(':');
    let hours = parts.next()?.parse::<u32>().ok()?;
    let minutes = parts.next()?.parse::<u32>().ok()?;
    let seconds = parts.next()?.parse::<u32>().ok()?;
    if parts.next().is_some() || minutes > 59 || seconds > 59 {
        return None;
    }
    Some(i64::from(hours) * 3600 + i64::from(minutes * 60 + seconds))
}

pub(crate) fn parse_submission_table(
    html: &str,
    user: &str,
    page: usize,
    vp: Option<(&str, i64)>,
) -> Result<SubmissionPage, SyncError> {
    if looks_like_login(html) {
        return Err(SyncError::auth(
            "QOJ 登录已失效，请在设置的 QOJ 卡片中重新读取浏览器 Cookie 并保存账号。",
        ));
    }
    let doc = Html::parse_document(html);
    let table = Selector::parse("table").unwrap();
    let tr = Selector::parse("tr").unwrap();
    let th = Selector::parse("th").unwrap();
    let td = Selector::parse("td").unwrap();
    let links = Selector::parse("a[href]").unwrap();
    let invalid = || {
        SyncError::error(format!(
            "无法确认 QOJ 第 {page} 页的提交记录，已保留原有数据。"
        ))
    };
    let more = doc
        .select(&links)
        .filter_map(|a| a.value().attr("href"))
        .any(|href| {
            href.split_once('?').is_some_and(|(_, query)| {
                query
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .split('&')
                    .any(|pair| {
                        pair.strip_prefix("page=")
                            .and_then(|s| s.parse::<usize>().ok())
                            == Some(page + 1)
                    })
            })
        });
    static PROBLEM: OnceLock<Regex> = OnceLock::new();
    static SUBMISSION: OnceLock<Regex> = OnceLock::new();
    let problem = PROBLEM.get_or_init(|| Regex::new(r"/problem/(\d+)(?:[/?#]|$)").unwrap());
    let submission =
        SUBMISSION.get_or_init(|| Regex::new(r"/submission/(\d+)(?:[/?#]|$)").unwrap());
    for table in doc.select(&table) {
        let headers: Vec<_> = table
            .select(&th)
            .map(|h| cell_text(h).to_ascii_lowercase())
            .collect();
        let column = |names: &[&str]| headers.iter().position(|h| names.contains(&h.as_str()));
        let result_col = column(&[
            "result",
            "verdict",
            "score",
            "结果",
            "评测结果",
            "得分",
            "分数",
        ]);
        let language_col = column(&["language", "语言", "编程语言"]);
        let owner_col = column(&["submitter", "user", "提交者", "用户名", "提交人"]);
        let mut rows = Vec::new();
        let mut data_rows = 0;
        for row in table.select(&tr) {
            let cells: Vec<_> = row.select(&td).collect();
            if cells.is_empty() {
                continue;
            }
            data_rows += 1;
            let anchors: Vec<_> = row.select(&links).collect();
            let find = |re: &Regex| {
                anchors.iter().find_map(|a| {
                    let captures = re.captures(a.value().attr("href")?)?;
                    Some((a, captures[1].to_owned()))
                })
            };
            let id = find(submission);
            let task = find(problem);
            if id.is_none() && task.is_none() {
                continue;
            }
            let (Some((_, id)), Some((anchor, pid))) = (id, task) else {
                if result_col.is_some() {
                    return Err(invalid());
                }
                continue;
            };
            let cell = |index: usize| cells.get(index).copied().map(cell_text);
            let owner = anchors
                .iter()
                .filter_map(|a| a.value().attr("href"))
                .find_map(|h| h.split_once("/user/profile/"))
                .map(|(_, name)| name.split(['/', '?', '#']).next().unwrap_or("").to_string())
                // Some QOJ tables render the submitter as a span and append a
                // contest marker ("sample #") instead of a profile link.
                .or_else(|| {
                    owner_col
                        .and_then(cell)
                        .map(|value| value.split_whitespace().next().unwrap_or("").to_string())
                });
            if !owner.is_some_and(|owner| owner.eq_ignore_ascii_case(user)) {
                return Err(SyncError::error(
                    "QOJ 返回了其他账号的提交，已取消本次读取。",
                ));
            }
            let submitted = column(&["submit time", "submission time", "提交时间"])
                .and_then(cell)
                .ok_or_else(invalid)?;
            let mut epoch = parse_qoj_time(&submitted);
            let mut relative_seconds = None;
            if let Some((contest, start)) = vp {
                let expected = format!("/contest/{contest}");
                let marker = anchors.iter().any(|a| {
                    cell_text(*a) == "#"
                        && a.value()
                            .attr("href")
                            .is_some_and(|h| h.ends_with(&expected))
                });
                if marker {
                    let elapsed = elapsed_seconds(&submitted).ok_or_else(invalid)?;
                    epoch = start.checked_add(elapsed).ok_or_else(invalid)?;
                    relative_seconds = Some(elapsed);
                }
            }
            if epoch <= 0 {
                return Err(invalid());
            }
            // Only the result cell may establish AC. IDs, memory and times can also contain 100.
            let result = result_col.and_then(cell).unwrap_or_default();
            let result = result
                .trim_end_matches(['✓', '✔', '✗', '✘'])
                .trim()
                .to_string();
            let score = result
                .trim_end_matches('分')
                .trim()
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite());
            let verdict = if score == Some(100.0) {
                "AC".into()
            } else if result.is_empty() || score.is_some() {
                "未知".into()
            } else {
                result
            };
            let measure = |names: &[&str], unit: &str| {
                column(names)
                    .and_then(cell)?
                    .to_ascii_lowercase()
                    .strip_suffix(unit)?
                    .trim()
                    .parse::<i64>()
                    .ok()
                    .filter(|v| *v >= 0)
            };
            rows.push(QojRow {
                relative_seconds,
                time_ms: measure(&["time", "用时", "运行时间"], "ms"),
                memory_bytes: measure(&["memory", "内存"], "kb")
                    .and_then(|kb| kb.checked_mul(1024)),
                submission: Submission {
                    platform: "qoj".into(),
                    account: user.into(),
                    source: "oj".into(),
                    source_day: None,
                    submission_id: id,
                    problem_key: pid.clone(),
                    problem_id: format!("#{pid}"),
                    problem_name: cell_text(*anchor),
                    problem_url: format!("https://qoj.ac/problem/{pid}"),
                    epoch_second: epoch,
                    language: language_col.and_then(cell).unwrap_or_default(),
                    difficulty: None,
                    participant_type: String::new(),
                    tags: vec![],
                },
                verdict,
                score,
            });
        }
        if !rows.is_empty() {
            if rows.len() != data_rows {
                return Err(invalid());
            }
            return Ok(SubmissionPage { rows, more });
        }
        let text = cell_text(table).to_lowercase();
        let empty = [
            "no submissions",
            "no records",
            "没有提交",
            "暂无记录",
            "暂无数据",
            "无记录",
        ]
        .iter()
        .any(|label| text.contains(label));
        if page == 1
            && !more
            && result_col.is_some()
            && column(&["problem", "题目", "试题"]).is_some()
            && column(&["submit time", "submission time", "提交时间"]).is_some()
            && (data_rows == 0
                || (data_rows == 1 && empty && table.select(&links).next().is_none()))
        {
            return Ok(SubmissionPage { rows, more: false });
        }
    }
    Err(invalid())
}

pub(crate) fn parse_qoj_time(s: &str) -> i64 {
    static TIME: OnceLock<Regex> = OnceLock::new();
    let re = TIME
        .get_or_init(|| Regex::new(r"(\d{4})-(\d{2})-(\d{2})\s+(\d{2}):(\d{2}):(\d{2})").unwrap());
    let Some(c) = re.captures(s) else {
        return 0;
    };
    let text = format!(
        "{}-{}-{}T{}:{}:{}+08:00",
        &c[1], &c[2], &c[3], &c[4], &c[5], &c[6]
    );
    chrono::DateTime::parse_from_rfc3339(&text)
        .map(|x| x.timestamp())
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_current_rating_from_profile_summary() {
        let html = "<section><h4>Rating</h4><div><strong>2,857</strong></div><h4>Rating changes</h4></section>";
        assert_eq!(parse_current_rating(html), Some(2857));
        assert_eq!(
            parse_current_rating("<h4>积分</h4><div>1800</div>"),
            Some(1800)
        );
    }
}

#[cfg(test)]
mod submission_tests {
    use super::*;

    fn page(result: &str) -> String {
        format!(
            r#"<table><thead><tr><th>ID</th><th>Problem</th><th>Submitter</th><th>Result</th><th>Language</th><th>Submit Time</th></tr></thead>
            <tbody><tr><td><a href="/submission/10001">#10001</a></td>
            <td><a href="/contest/21/problem/100">A</a></td>
            <td><a href="/user/profile/sample">sample</a></td>
            <td>{result}</td><td>C++20</td><td>2026-01-01 08:00:00</td></tr></tbody></table>"#
        )
    }

    #[test]
    fn reads_only_the_result_column_and_exact_next_page() {
        let html = page("Wrong Answer") + r#"<a href="?page=20">20</a>"#;
        let data = parse_page(&html, "sample", 1).unwrap();
        assert!(!data.more);
        assert!(!data.rows[0].accepted());
        assert_eq!(data.rows[0].verdict, "Wrong Answer");
        let html = page("AC ✓") + r#"<a href="?submitter=sample&amp;page=2">2</a>"#;
        let data = parse_page(&html, "sample", 1).unwrap();
        assert!(data.more);
        let row = &data.rows[0];
        assert!(row.accepted());
        assert_eq!(row.submission.submission_id, "10001");
        assert_eq!(row.submission.problem_key, "100");
        assert_eq!(row.submission.epoch_second, 1767225600);
        assert_eq!(row.submission.language, "C++20");
        assert!(parse_page(&page("100"), "sample", 1).unwrap().rows[0].accepted());
        let html = page("通过").replace("Result", "评测结果");
        assert!(parse_page(&html, "sample", 1).unwrap().rows[0].accepted());
        assert!(!parse_page(&page(""), "sample", 1).unwrap().rows[0].accepted());
    }

    #[test]
    fn invalid_or_incomplete_pages_are_not_empty_history() {
        for html in [
            "<title>Just a moment...</title>".into(),
            "No submissions Problem Submit Time".into(),
            page("100").replace("2026-01-01", "not-a-date"),
            page("100").replace("/submission/", "/invalid/"),
            page("100").replace("sample", "another-user"),
        ] {
            assert!(parse_page(&html, "sample", 1).is_err());
            assert!(parse_page(&html, "sample", 2).is_err());
        }
        let empty =
            "<table><tr><th>题目</th><th>结果</th><th>提交时间</th></tr><tbody></tbody></table>";
        assert!(parse_page(empty, "sample", 1).unwrap().rows.is_empty());
        assert!(parse_page(empty, "sample", 2).is_err());
        assert!(
            matches!(parse_page("<title>Login - QOJ.ac</title>", "sample", 1),
            Err(error) if error.status == "auth_required")
        );
    }

    #[test]
    fn reads_current_submitter_cells_with_a_contest_marker() {
        let html = page("AC ✓").replace(
            r#"<td><a href="/user/profile/sample">sample</a></td>"#,
            r#"<td><span class="uoj-username">sample</span> <sup><a href="/contest/21">#</a></sup></td>"#,
        );
        let data = parse_page(&html, "sample", 1).unwrap();
        assert_eq!(data.rows.len(), 1);
        assert_eq!(data.rows[0].submission.submission_id, "10001");
        assert!(parse_page(&html, "another-user", 1).is_err());
    }

    #[test]
    fn recognizes_cloudflare_challenge_pages() {
        assert!(looks_like_challenge(
            "<html><head><title>Just a moment...</title></head><body>Enable JavaScript and cookies to continue. Cloudflare</body></html>"
        ));
        assert!(looks_like_challenge("<title>请稍候…</title>"));
        assert!(!looks_like_challenge("<title>Submissions - QOJ.ac</title>"));
    }
}
