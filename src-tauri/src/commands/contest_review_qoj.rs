use super::{element_text, Html, ReviewContest, ReviewProblem, ReviewSubmission, Selector};
use crate::app::state::AppState;
use crate::sync::{
    polite_sleep,
    qoj::{looks_like_login, parse_qoj_time, parse_submission_table, Pages, QojRow},
};
use std::collections::{HashMap, HashSet};

fn participation(html: &str, id: &str) -> Result<(String, i64), String> {
    if looks_like_login(html) {
        return Err("QOJ 登录已失效，请在设置中更新所选账号的 Cookie。".into());
    }
    let doc = Html::parse_document(html);
    let path = format!("/contest/{id}");
    let link = Selector::parse("a[href]").unwrap();
    let mut found = None;
    for row in doc.select(&Selector::parse("table tr").unwrap()) {
        let Some(a) = row.select(&link).find(|a| {
            a.value()
                .attr("href")
                .is_some_and(|href| href.ends_with(&path))
        }) else {
            continue;
        };
        let start = parse_qoj_time(&element_text(row));
        if start <= 0 {
            continue;
        }
        if found
            .as_ref()
            .is_some_and(|(_, previous)| *previous != start)
        {
            return Err("该比赛有多个 VP 开始时间，无法确定场次。".into());
        }
        found = Some((element_text(a), start));
    }
    found.ok_or_else(|| {
        "所选账号的 QOJ 个人页中没有找到这场 VP 的开始时间，请核对账号和比赛 ID。".into()
    })
}

fn problems(html: &str, id: &str) -> Result<(Vec<ReviewProblem>, HashMap<String, String>), String> {
    let doc = Html::parse_document(html);
    let prefix = format!("/contest/{id}/problem/");
    let link = Selector::parse("a[href]").unwrap();
    let cell = Selector::parse("td").unwrap();
    let mut tasks = Vec::new();
    let mut labels = HashMap::new();
    for row in doc.select(&Selector::parse("table tr").unwrap()) {
        let Some((a, pid)) = row.select(&link).find_map(|a| {
            let href = a.value().attr("href")?;
            let (_, rest) = href.split_once(&prefix)?;
            let pid = rest.split(['/', '?', '#']).next()?;
            (!pid.is_empty() && pid.bytes().all(|c| c.is_ascii_digit()))
                .then_some((a, pid.to_string()))
        }) else {
            continue;
        };
        let Some(index) = row.select(&cell).next().map(element_text) else {
            continue;
        };
        if index.is_empty() || labels.contains_key(&pid) {
            continue;
        }
        labels.insert(pid.clone(), index.clone());
        tasks.push(ReviewProblem {
            id: index,
            name: element_text(a),
            url: format!("https://qoj.ac{prefix}{pid}"),
            statement: String::new(),
            time_limit: String::new(),
            memory_limit: String::new(),
        });
    }
    if tasks.is_empty() {
        return Err("未读到 QOJ 比赛题目，请确认所选账号能打开该比赛。".into());
    }
    Ok((tasks, labels))
}

fn submission(
    row: QojRow,
    labels: &HashMap<String, String>,
    start: i64,
    include_post: bool,
) -> Result<Option<ReviewSubmission>, String> {
    let s = row.submission;
    let post = row.relative_seconds.is_none();
    if s.epoch_second < start || (post && !include_post) {
        return Ok(None);
    }
    let problem_id = labels
        .get(&s.problem_key)
        .ok_or("QOJ 提交与比赛题号不一致，已停止生成。")?
        .clone();
    Ok(Some(ReviewSubmission {
        url: format!("https://qoj.ac/submission/{}", s.submission_id),
        id: s.submission_id,
        problem_id,
        epoch_second: s.epoch_second,
        relative_seconds: row.relative_seconds,
        post_contest: post,
        verdict: row.verdict,
        score: row.score,
        time_ms: row.time_ms,
        memory_bytes: row.memory_bytes,
        language: if s.language.is_empty() {
            "未知".into()
        } else {
            s.language
        },
        source: None,
    }))
}

fn source(html: &str) -> Option<(String, String)> {
    let doc = Html::parse_document(html);
    let pre = doc
        .select(&Selector::parse("pre.sh_sourceCode").unwrap())
        .next()?;
    let code = pre
        .select(&Selector::parse("code").unwrap())
        .next()
        .unwrap_or(pre);
    let language = code
        .value()
        .classes()
        .find_map(|name| name.strip_prefix("sh_"))
        .filter(|name| *name != "sourceCode")
        .unwrap_or("未知");
    let text = code.text().collect::<String>();
    (!text.trim().is_empty()).then(|| (text, language.to_string()))
}

fn statement(html: &str) -> String {
    let doc = Html::parse_document(html);
    doc.select(
        &Selector::parse("#problem-statement, .problem-statement, .uoj-problem-statement").unwrap(),
    )
    .next()
    .map(|e| {
        e.text()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    })
    .unwrap_or_default()
}

pub(super) async fn load(
    state: &AppState,
    account: &str,
    id: &str,
    secret: &str,
    include_post: bool,
    with_source: bool,
) -> Result<ReviewContest, String> {
    let mut pages = Pages::new(&state.client, secret, state.qoj_app.as_ref(), account)
        .map_err(|e| e.message)?;
    let profile = format!(
        "https://qoj.ac/user/profile/{}",
        urlencoding::encode(account)
    );
    let (name, start) = participation(&pages.read(&profile).await.map_err(|e| e.message)?, id)?;
    let url = format!("https://qoj.ac/contest/{id}");
    let (mut problems, labels) = problems(&pages.read(&url).await.map_err(|e| e.message)?, id)?;
    let mut submissions = Vec::new();
    let mut seen = HashSet::new();
    for page in 1..=100 {
        let html = pages
            .read(&format!("{url}/submissions?page={page}"))
            .await
            .map_err(|e| e.message)?;
        let data = parse_submission_table(&html, account, page, Some((id, start)))
            .map_err(|e| e.message)?;
        let before = seen.len();
        for row in data.rows {
            if seen.insert(row.submission.submission_id.clone()) {
                if let Some(item) = submission(row, &labels, start, include_post)? {
                    submissions.push(item);
                }
            }
        }
        if !data.more {
            break;
        }
        if seen.len() == before || page == 100 {
            return Err("QOJ 场内提交分页未完成，无法确认完整时间线。".into());
        }
        polite_sleep(350).await;
    }
    if !submissions.iter().any(|s| !s.post_contest) {
        return Err("未找到该账号带 VP 标记的赛时提交，请核对登录账号和比赛场次。".into());
    }
    submissions.sort_by_key(|s| (s.epoch_second, s.id.parse::<u64>().unwrap_or_default()));
    let mut notes = Vec::new();
    if submissions.iter().any(|s| s.verdict == "未知") {
        notes.push("部分提交没有可确认的判题结果，已保留为未知。".into());
    }
    // Preview only probes the first submission. Export retries every entry independently.
    let limit = if with_source { submissions.len() } else { 1 };
    for item in submissions.iter_mut().take(limit) {
        if let Ok(html) = pages.read(&item.url).await {
            if let Some((text, lang)) = source(&html) {
                item.source = Some(text);
                if item.language == "未知" {
                    item.language = lang;
                }
            }
        }
        if with_source {
            polite_sleep(250).await;
        }
    }
    if !with_source && submissions[0].source.is_none() {
        notes.push("抽查未读到源码，生成时会逐条尝试。".into());
    }
    if with_source {
        for problem in &mut problems {
            if let Ok(html) = pages.read(&problem.url).await {
                problem.statement = statement(&html);
            }
            polite_sleep(250).await;
        }
        let missing = problems.iter().filter(|p| p.statement.is_empty()).count();
        if missing > 0 {
            notes.push(format!("{missing} 道题未取得文本题面，已保留原题链接。"));
        }
    }
    notes.push(
        "按 QOJ 个人页的 VP 开始时间和场内相对时间复盘。未提供 VP 排名、罚时和总时长。".into(),
    );
    Ok(ReviewContest {
        platform: "qoj".into(),
        id: id.into(),
        name,
        url,
        account: account.into(),
        start_epoch: Some(start),
        duration_seconds: None,
        rank: None,
        score: None,
        penalty: None,
        problems,
        submissions,
        notes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROFILE: &str = r#"<h4>Virtual Participations</h4><table><tr><th>Name</th><th>Start time</th></tr><tr><td><a href="/contest/7">Sample Cup</a></td><td>2026-01-01 08:00:00</td></tr></table>"#;
    const TASKS: &str = r#"<table><tr><td>A</td><td><a href="/contest/7/problem/100">Test</a></td></tr><tr><td>B</td><td><a href="/contest/71/problem/101">Other</a></td></tr></table>"#;
    fn table(user: &str, marker: &str, time: &str, result: &str) -> String {
        format!(
            r#"<table><tr><th>ID</th><th>题目</th><th>提交者</th><th>结果</th><th>用时</th><th>内存</th><th>文件大小</th><th>提交时间</th></tr>
        <tr><td><a href="/submission/1001">#1001</a></td><td><a href="/contest/7/problem/100">A. Test</a></td>
        <td><a href="//qoj.ac/user/profile/{user}">{user}</a> {marker}</td><td>{result}</td><td>35ms</td><td>20kb</td><td>1kb</td><td><small>{time}</small></td></tr></table>"#
        )
    }
    const MARK: &str = r#"<sup><a href="/contest/7">#</a></sup>"#;

    #[test]
    fn recognizes_vp_time_and_keeps_failures_separate_from_practice() {
        let (title, start) = participation(PROFILE, "7").unwrap();
        assert_eq!(title, "Sample Cup");
        assert_eq!(start, 1767225600);
        let (tasks, labels) = problems(TASKS, "7").unwrap();
        assert_eq!(tasks.len(), 1);
        let read = |mark, time, result, post| {
            let data = parse_submission_table(
                &table("sample", mark, time, result),
                "sample",
                1,
                Some(("7", start)),
            )
            .unwrap();
            submission(data.rows.into_iter().next().unwrap(), &labels, start, post).unwrap()
        };
        let wa = read(MARK, "01:00:05", "WA", false).unwrap();
        assert_eq!(wa.epoch_second, start + 3605);
        assert_eq!(wa.relative_seconds, Some(3605));
        assert_eq!(wa.problem_id, "A");
        assert_eq!(wa.verdict, "WA");
        assert_eq!(wa.memory_bytes, Some(20480));
        assert_eq!(wa.time_ms, Some(35));
        assert!(!wa.post_contest);
        assert!(read("", "2026-01-01 07:59:59", "AC ✓", true).is_none());
        assert!(read("", "2026-01-02 08:00:00", "AC ✓", false).is_none());
        assert!(
            read("", "2026-01-02 08:00:00", "AC ✓", true)
                .unwrap()
                .post_contest
        );
        assert_eq!(read(MARK, "00:25:00", "", false).unwrap().verdict, "未知");
        let contest = ReviewContest {
            platform: "qoj".into(),
            id: "7".into(),
            name: title,
            url: "https://qoj.ac/contest/7".into(),
            account: "sample".into(),
            start_epoch: Some(start),
            duration_seconds: None,
            rank: None,
            score: None,
            penalty: None,
            problems: tasks,
            submissions: vec![wa],
            notes: vec![],
        };
        let docs = super::super::render_documents(&contest, false, "partial", &[]);
        assert_eq!(docs.len(), 4);
        assert!(docs[3].1.contains("虚拟参赛（VP）"));
        assert!(docs[3].1.contains("1001 · WA"));
        assert!(!docs[3].1.contains("正式比赛"));
    }

    #[test]
    fn rejects_ambiguous_start_other_accounts_and_bad_timestamps() {
        assert!(participation(PROFILE, "71").is_err());
        assert!(participation(
            &format!("{}{}", PROFILE, PROFILE.replace("08:00", "09:00")),
            "7"
        )
        .is_err());
        for html in [
            table("other", MARK, "00:24:00", "WA"),
            table("sample", MARK, "00:60:00", "WA"),
            table("sample", "", "00:23:17", "WA"),
            table("sample", &MARK.replace("/7", "/8"), "00:23:17", "WA"),
        ] {
            assert!(parse_submission_table(&html, "sample", 1, Some(("7", 1767225600))).is_err());
        }
    }

    #[test]
    fn restricts_source_to_the_program_block() {
        assert!(source("<pre>sample output</pre>").is_none());
        let html = r#"<pre class="sh_sourceCode"><code class="sh_cpp">x &lt; y</code></pre>"#;
        assert_eq!(source(html), Some(("x < y".into(), "cpp".into())));
    }
}
