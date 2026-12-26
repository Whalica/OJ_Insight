use crate::app::state::AppState;
use crate::db;
use crate::infrastructure::logging::log_event;
use crate::models::SyncResult;

pub(crate) async fn sync_platform(
    state: &AppState,
    platform: &str,
    full: bool,
) -> Result<SyncResult, String> {
    let _operation = state.operations.enter()?;
    let accounts = {
        let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
        db::get_accounts(&conn)?
            .into_iter()
            .filter(|entry| entry.platform == platform && !entry.account.trim().is_empty())
            .collect::<Vec<_>>()
    };
    if accounts.is_empty() {
        return Err(format!("{} 尚未填写账号", platform));
    }

    let mut inserted = 0;
    let mut updated = 0;
    let mut activity_added = 0;
    let mut activity_updated = 0;
    let mut records_added = 0;
    let mut records_updated = 0;
    let mut succeeded = 0;
    let mut partial = false;
    let mut failures = Vec::new();
    let mut auth_failures = 0;
    let mut advisories = Vec::new();

    for account in accounts {
        let cursor = {
            let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
            let needs_tag_backfill = db::needs_tag_backfill(&conn, platform, &account.account)?;
            let needs_difficulty_backfill =
                db::needs_nowcoder_difficulty_backfill(&conn, platform, &account.account)?;
            let cursor = if full || needs_tag_backfill || needs_difficulty_backfill {
                0
            } else {
                db::get_cursor(&conn, platform, &account.account)?
            };
            db::mark_syncing(&conn, platform, &account.account)?;
            cursor
        };
        log_event(
            &state.log_dir,
            platform,
            if full {
                "full rebuild started"
            } else {
                "incremental sync started"
            },
            &account.secret,
        );

        match super::fetch_platform(
            &state.client,
            &account,
            full || cursor == 0,
            cursor,
            &state.data_dir.join("public-cache"),
        )
        .await
        {
            Ok(mut remote) => {
                partial |= remote.activity_only && platform != "luogu";
                if remote.ratings.is_none()
                    && (platform == "codeforces"
                        || platform == "atcoder"
                        || (platform == "leetcode"
                            && !account.account.to_ascii_lowercase().starts_with("cn:")))
                {
                    remote.notes.push(
                        "警告：Rating 暂未更新，已有 Rating 缓存保留；提交同步不受影响".into(),
                    );
                }
                // The configured identifier is the stable local account key. Some
                // providers return a display name, which must not split one account.
                remote.account = account.account.trim().to_string();
                for submission in &mut remote.submissions {
                    submission.account = remote.account.clone();
                }
                let counts = {
                    let mut conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
                    db::apply_remote(&mut conn, &remote)
                };
                let counts = match counts {
                    Ok(value) => value,
                    Err(message) => {
                        let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
                        db::mark_failed(&conn, platform, &account.account, "error", &message)?;
                        failures.push(format!("{}：{}", account.account, message));
                        log_event(&state.log_dir, platform, &message, &account.secret);
                        continue;
                    }
                };
                {
                    let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
                    let _ = db::refresh_running_training_matches(&conn);
                }
                for note in &remote.notes {
                    if let Some(warning) = note.strip_prefix("警告：") {
                        advisories.push(format!("{}：{}", account.account, warning));
                    }
                }
                inserted += counts.0;
                updated += counts.1;
                if remote.activity_only && (!remote.aggregates.is_empty() || platform == "luogu") {
                    activity_added += counts.0;
                    activity_updated += counts.1;
                } else {
                    records_added += counts.0;
                    records_updated += counts.1;
                }
                succeeded += 1;
                log_event(
                    &state.log_dir,
                    platform,
                    &format!(
                        "sync completed account={} inserted={} updated={}",
                        account.account, counts.0, counts.1
                    ),
                    &account.secret,
                );
            }
            Err(err) => {
                let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
                let _ =
                    db::mark_failed(&conn, platform, &account.account, &err.status, &err.message);
                auth_failures += usize::from(err.status == "auth_required");
                failures.push(format!("{}：{}", account.account, err.message));
                log_event(
                    &state.log_dir,
                    platform,
                    &format!("sync failed status={} message={}", err.status, err.message),
                    &account.secret,
                );
            }
        }
    }

    if succeeded == 0 {
        let message = failures.join("；");
        let status = if auth_failures == failures.len() {
            "auth_required"
        } else {
            "error"
        };
        let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.execute(
            "UPDATE sync_state SET status=?,message=? WHERE platform=?",
            rusqlite::params![status, message, platform],
        )
        .map_err(|e| e.to_string())?;
        return Err(message);
    }

    let suffix = if failures.is_empty() {
        String::new()
    } else {
        format!(" · {} 个账号失败", failures.len())
    };
    let status = if failures.is_empty() && advisories.is_empty() {
        "ok"
    } else {
        "warning"
    };
    let mut units = Vec::new();
    if activity_added > 0 || activity_updated > 0 || platform == "luogu" {
        units.push(format!(
            "公开活动计数增加 {activity_added}，调整 {activity_updated}"
        ));
    }
    if records_added > 0 || records_updated > 0 || units.is_empty() {
        units.push(format!(
            "逐题记录新增 {records_added}，更新 {records_updated}"
        ));
    }
    let mut message = format!("同步成功 · {}{suffix}", units.join("；"));
    for detail in failures.iter().chain(advisories.iter()) {
        message.push_str(&format!("；{detail}"));
    }
    {
        let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
        conn.execute(
            "UPDATE sync_state SET status=?,message=? WHERE platform=?",
            rusqlite::params![status, message, platform],
        )
        .map_err(|e| e.to_string())?;
    }

    Ok(SyncResult {
        platform: platform.into(),
        inserted,
        updated,
        message,
        status: status.into(),
        partial,
    })
}

pub(crate) async fn sync_all(state: &AppState) -> Result<Vec<SyncResult>, String> {
    let mut configured = {
        let conn = state.db.lock().map_err(|_| "数据库锁异常".to_string())?;
        db::get_accounts(&conn)?
            .into_iter()
            .filter(|account| !account.account.trim().is_empty())
            .map(|account| account.platform)
            .collect::<Vec<_>>()
    };
    configured.sort();
    configured.dedup();

    let mut out = Vec::new();
    for platform in configured {
        match sync_platform(state, &platform, false).await {
            Ok(result) => out.push(result),
            Err(message) => out.push(SyncResult {
                platform,
                inserted: 0,
                updated: 0,
                message,
                status: "error".into(),
                partial: false,
            }),
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qoj_without_login_preserves_auth_status_and_cached_records() {
        let dir = std::env::temp_dir().join(format!("oji-qoj-sync-{}", std::process::id()));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        let state = AppState::initialize(dir.clone()).unwrap();
        {
            let mut conn = state.db.lock().unwrap();
            db::save_account(&mut conn, "qoj", "sample", "").unwrap();
            conn.execute("INSERT INTO submissions(platform,account,submission_id,problem_key,problem_id,problem_name,problem_url,epoch_second,language) VALUES('qoj','sample','1','1','1','A','',1,'')", []).unwrap();
        }
        for full in [false, true] {
            assert!(runtime
                .block_on(sync_platform(&state, "qoj", full))
                .is_err());
            let conn = state.db.lock().unwrap();
            let status = db::statuses(&conn)
                .unwrap()
                .into_iter()
                .find(|s| s.platform == "qoj")
                .unwrap();
            assert_eq!(status.status, "auth_required");
            assert_eq!(status.cached_records, 1);
            assert!(status.last_success.is_none());
        }
        drop(state);
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// Real-account check. It reads only this machine's Chrome QOJ session,
    /// verifies the selected account, runs a full sync, and prints the result.
    /// Set `OJ_INSIGHT_QOJ_ACCOUNT` to the handle logged in at local Chrome, and
    /// optionally `OJ_INSIGHT_QOJ_EXPECTED_ACCEPTED`, `OJ_INSIGHT_QOJ_EXPECTED_UNIQUE`
    /// and `OJ_INSIGHT_QOJ_FORCE_BROWSER=1`. Run it with:
    /// `cargo test --locked qoj_live_chrome_session_syncs_the_selected_account -- --ignored --nocapture`
    #[test]
    #[ignore = "requires a logged-in QOJ session in local Chrome and network access"]
    fn qoj_live_chrome_session_syncs_the_selected_account() {
        let account = std::env::var("OJ_INSIGHT_QOJ_ACCOUNT")
            .expect("set OJ_INSIGHT_QOJ_ACCOUNT to the QOJ handle logged in at Chrome");
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .unwrap();
        let imported_at = std::time::Instant::now();
        let cookie = runtime
            .block_on(super::super::qoj_browser::read_and_verify_qoj_cookie(&account))
            .expect("read and verify local Chrome QOJ cookies");
        let import_elapsed = imported_at.elapsed();

        let dir = std::env::temp_dir().join(format!("oji-qoj-live-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let state = AppState::initialize(dir.clone()).unwrap();
        {
            let mut conn = state.db.lock().unwrap();
            db::save_account(&mut conn, "qoj", &account, &cookie).unwrap();
        }
        let sync_at = std::time::Instant::now();
        let force_browser = std::env::var_os("OJ_INSIGHT_QOJ_FORCE_BROWSER").is_some();
        crate::sync::qoj::FORCE_BROWSER.store(force_browser, std::sync::atomic::Ordering::SeqCst);
        let result = runtime.block_on(sync_platform(&state, "qoj", true));
        crate::sync::qoj::FORCE_BROWSER.store(false, std::sync::atomic::Ordering::SeqCst);
        result.expect("full QOJ sync");
        let sync_elapsed = sync_at.elapsed();
        let (rows, problems) = {
            let conn = state.db.lock().unwrap();
            let rows: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM submissions WHERE platform='qoj' AND account=?",
                    [&account],
                    |row| row.get(0),
                )
                .unwrap();
            let problems: i64 = conn
                .query_row(
                    "SELECT COUNT(DISTINCT problem_key) FROM submissions WHERE platform='qoj' AND account=?",
                    [&account],
                    |row| row.get(0),
                )
                .unwrap();
            (rows, problems)
        };
        eprintln!(
            "live QOJ sync account={account} accepted_submissions={rows} unique_problems={problems} import_ms={} sync_ms={} cookie_bytes={}",
            import_elapsed.as_millis(),
            sync_elapsed.as_millis(),
            cookie.len()
        );
        if let Ok(expected) = std::env::var("OJ_INSIGHT_QOJ_EXPECTED_ACCEPTED") {
            assert_eq!(rows.to_string(), expected, "accepted submission count");
        }
        if let Ok(expected) = std::env::var("OJ_INSIGHT_QOJ_EXPECTED_UNIQUE") {
            assert_eq!(problems.to_string(), expected, "unique solved problem count");
        }
        assert!(rows > 0, "expected at least one accepted submission");
        assert!(problems > 0, "expected at least one solved problem");
        drop(state);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
