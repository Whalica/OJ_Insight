use rusqlite::{params, Connection, OptionalExtension, Transaction};

use crate::models::KnowledgeBucket;
use crate::training::{CanonicalProblem, Contest, ContestInput, ProblemSet, ProblemSetInput, ProblemSetProblem, TrainingMatch, TrainingMatchProblem, VpSubmission};

const TRAINING_SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS nowcoder_alias_attempts (
  problem_key TEXT PRIMARY KEY,
  attempted_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS nowcoder_problem_aliases (
  alias_key TEXT PRIMARY KEY,
  problem_id TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_nowcoder_problem_aliases_id ON nowcoder_problem_aliases(problem_id);
CREATE VIEW IF NOT EXISTS solved_problem_keys AS
  SELECT platform,problem_key FROM submissions
  UNION SELECT platform,problem_key FROM solved_inventory
  UNION SELECT 'nowcoder',target.alias_key
    FROM nowcoder_problem_aliases source
    JOIN nowcoder_problem_aliases target ON target.problem_id=source.problem_id
    JOIN submissions s ON s.platform='nowcoder' AND s.problem_key=source.alias_key
  UNION SELECT 'nowcoder',target.alias_key
    FROM nowcoder_problem_aliases source
    JOIN nowcoder_problem_aliases target ON target.problem_id=source.problem_id
    JOIN solved_inventory i ON i.platform='nowcoder' AND i.problem_key=source.alias_key;
CREATE VIEW IF NOT EXISTS training_solved_submissions AS
  SELECT platform,problem_key,epoch_second FROM submissions
  UNION ALL SELECT 'nowcoder',target.alias_key,s.epoch_second
    FROM nowcoder_problem_aliases source
    JOIN nowcoder_problem_aliases target ON target.problem_id=source.problem_id AND target.alias_key<>source.alias_key
    JOIN submissions s ON s.platform='nowcoder' AND s.problem_key=source.alias_key;
CREATE TABLE IF NOT EXISTS canonical_problems (
  platform TEXT NOT NULL,
  problem_key TEXT NOT NULL,
  problem_id TEXT NOT NULL DEFAULT '',
  name TEXT NOT NULL DEFAULT '',
  url TEXT NOT NULL DEFAULT '',
  difficulty TEXT,
  tags TEXT NOT NULL DEFAULT '[]',
  training_suitability REAL,
  observation_dependency REAL,
  implementation_load REAL,
  knowledge_dependency REAL,
  interactive INTEGER NOT NULL DEFAULT 0,
  output_only INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY(platform, problem_key)
);
CREATE TABLE IF NOT EXISTS problem_sets (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  set_type TEXT NOT NULL DEFAULT 'static',
  tag_visibility TEXT NOT NULL DEFAULT 'after_ac',
  source_set_id INTEGER,
  source_url TEXT,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS problem_set_problems (
  set_id INTEGER NOT NULL,
  position INTEGER NOT NULL,
  platform TEXT NOT NULL,
  problem_key TEXT NOT NULL,
  role TEXT NOT NULL DEFAULT 'Core',
  note TEXT NOT NULL DEFAULT '',
  PRIMARY KEY(set_id, position),
  UNIQUE(set_id, platform, problem_key),
  FOREIGN KEY(set_id) REFERENCES problem_sets(id) ON DELETE CASCADE,
  FOREIGN KEY(platform, problem_key) REFERENCES canonical_problems(platform, problem_key)
);
CREATE TABLE IF NOT EXISTS training_matches (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  problem_set_id INTEGER,
  title TEXT NOT NULL,
  mode TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'running',
  tag_visibility TEXT NOT NULL DEFAULT 'after_ac',
  target_solve_rate_min REAL NOT NULL,
  target_solve_rate_max REAL NOT NULL,
  duration_minutes INTEGER NOT NULL,
  started_at INTEGER NOT NULL,
  ended_at INTEGER,
  created_at INTEGER NOT NULL,
  FOREIGN KEY(problem_set_id) REFERENCES problem_sets(id) ON DELETE SET NULL
);
CREATE TABLE IF NOT EXISTS training_match_problems (
  match_id INTEGER NOT NULL,
  position INTEGER NOT NULL,
  platform TEXT NOT NULL,
  problem_key TEXT NOT NULL,
  role TEXT NOT NULL,
  note TEXT NOT NULL DEFAULT '',
  solved INTEGER NOT NULL DEFAULT 0,
  solved_at INTEGER,
  feedback TEXT,
  PRIMARY KEY(match_id, position),
  UNIQUE(match_id, platform, problem_key),
  FOREIGN KEY(match_id) REFERENCES training_matches(id) ON DELETE CASCADE,
  FOREIGN KEY(platform, problem_key) REFERENCES canonical_problems(platform, problem_key)
);
CREATE INDEX IF NOT EXISTS idx_training_match_status ON training_matches(status, started_at);
CREATE TABLE IF NOT EXISTS contests (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  title TEXT NOT NULL,
  description TEXT NOT NULL DEFAULT '',
  origin TEXT NOT NULL DEFAULT 'manual',
  source_set_id INTEGER,
  mode TEXT NOT NULL DEFAULT 'balanced',
  duration_minutes INTEGER NOT NULL DEFAULT 120,
  tag_visibility TEXT NOT NULL DEFAULT 'after_ac',
  target_solve_rate_min REAL NOT NULL DEFAULT 0.5,
  target_solve_rate_max REAL NOT NULL DEFAULT 0.7,
  problems_json TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS vp_submissions (
  match_id INTEGER NOT NULL,
  platform TEXT NOT NULL,
  problem_key TEXT NOT NULL,
  submitted_at INTEGER NOT NULL,
  verdict TEXT NOT NULL,
  source_url TEXT NOT NULL,
  PRIMARY KEY(match_id,platform,problem_key,submitted_at,source_url),
  FOREIGN KEY(match_id) REFERENCES training_matches(id) ON DELETE CASCADE
);
CREATE TABLE IF NOT EXISTS vp_code_files (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  match_id INTEGER NOT NULL,
  position INTEGER NOT NULL,
  name TEXT NOT NULL,
  content BLOB NOT NULL,
  FOREIGN KEY(match_id) REFERENCES training_matches(id) ON DELETE CASCADE
);
"#;

pub(super) fn initialize_training_schema(tx: &Transaction<'_>) -> Result<(), String> {
    tx.execute_batch(TRAINING_SCHEMA).map_err(|e| format!("初始化 Training 数据库失败：{e}"))?;
    super::connection::ensure_column(tx, "training_matches", "contest_id", "INTEGER")?;
    super::connection::ensure_column(tx, "training_matches", "scheduled_start_at", "INTEGER")?;
    super::connection::ensure_column(tx, "training_matches", "countdown_seconds", "INTEGER NOT NULL DEFAULT 0")?;
    super::connection::ensure_column(tx, "training_matches", "paused_at", "INTEGER")?;
    super::connection::ensure_column(tx, "training_matches", "total_paused_seconds", "INTEGER NOT NULL DEFAULT 0")?;
    super::connection::ensure_column(tx, "training_matches", "general_note", "TEXT NOT NULL DEFAULT ''")?;
    super::connection::ensure_column(tx, "training_match_problems", "solution_note", "TEXT NOT NULL DEFAULT ''")?;
    Ok(())
}

fn tags(value: &str) -> Vec<String> { serde_json::from_str(value).unwrap_or_default() }

fn valid_nowcoder_numeric_id(value: &str) -> bool {
    !value.is_empty() && !value.starts_with('0') && value.bytes().all(|byte| byte.is_ascii_digit())
}

fn valid_nowcoder_alias(value: &str, problem_id: &str) -> bool {
    if value == problem_id { return true; }
    if let Some((contest, index)) = value.split_once('/') {
        return valid_nowcoder_numeric_id(contest) && !index.is_empty()
            && index.bytes().all(|byte| byte.is_ascii_alphanumeric());
    }
    // Practice UUIDs have a different shape from the numeric questionId field.
    value.len() == 32 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// Store identities verified against the public NowCoder problem page. An alias
/// must never be silently moved to another problem, even in a partly valid batch.
pub fn save_nowcoder_problem_aliases(conn: &Connection, problem_id: &str, aliases: &[String]) -> Result<(), String> {
    if !valid_nowcoder_numeric_id(problem_id) || aliases.iter().any(|alias| !valid_nowcoder_alias(alias, problem_id)) {
        return Err("牛客题目别名格式无效".into());
    }
    let tx = conn.unchecked_transaction().map_err(|error| error.to_string())?;
    let keys = std::iter::once(problem_id).chain(aliases.iter().map(String::as_str));
    for key in keys.clone() {
        let existing: Option<String> = tx.query_row(
            "SELECT problem_id FROM nowcoder_problem_aliases WHERE alias_key=?", [key], |row| row.get(0),
        ).optional().map_err(|error| error.to_string())?;
        if existing.as_deref().is_some_and(|existing| existing != problem_id) {
            return Err(format!("牛客题目别名存在冲突：{key}"));
        }
    }
    for key in keys {
        tx.execute("INSERT OR IGNORE INTO nowcoder_problem_aliases(alias_key,problem_id) VALUES(?,?)", params![key,problem_id])
            .map_err(|error| error.to_string())?;
    }
    tx.commit().map_err(|error| error.to_string())
}

pub fn has_nowcoder_problem_alias(conn: &Connection, key: &str) -> Result<bool, String> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM nowcoder_problem_aliases WHERE alias_key=?)", [key], |row| row.get(0))
        .map_err(|error| error.to_string())
}

fn row_problem(row: &rusqlite::Row<'_>, offset: usize) -> rusqlite::Result<CanonicalProblem> {
    let platform: String = row.get(offset)?;
    let problem_key: String = row.get(offset + 1)?;
    Ok(CanonicalProblem {
        canonical_id: format!("{platform}:{problem_key}"), platform, problem_key,
        problem_id: row.get(offset + 2)?, name: row.get(offset + 3)?, url: row.get(offset + 4)?, difficulty: row.get(offset + 5)?,
        tags: tags(&row.get::<_, String>(offset + 6)?), training_suitability: row.get(offset + 7)?, observation_dependency: row.get(offset + 8)?,
        implementation_load: row.get(offset + 9)?, knowledge_dependency: row.get(offset + 10)?, interactive: row.get::<_, i64>(offset + 11)? != 0,
        output_only: row.get::<_, i64>(offset + 12)? != 0,
    })
}

fn upsert_problem(tx: &Transaction<'_>, problem: &CanonicalProblem, now: i64) -> Result<(), String> {
    let tags = serde_json::to_string(&problem.tags).map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO canonical_problems(platform,problem_key,problem_id,name,url,difficulty,tags,training_suitability,observation_dependency,implementation_load,knowledge_dependency,interactive,output_only,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?,?,?) ON CONFLICT(platform,problem_key) DO UPDATE SET problem_id=excluded.problem_id,name=excluded.name,url=excluded.url,difficulty=excluded.difficulty,tags=excluded.tags,training_suitability=excluded.training_suitability,observation_dependency=excluded.observation_dependency,implementation_load=excluded.implementation_load,knowledge_dependency=excluded.knowledge_dependency,interactive=excluded.interactive,output_only=excluded.output_only,updated_at=excluded.updated_at",
        params![problem.platform,problem.problem_key,problem.problem_id,problem.name,problem.url,problem.difficulty,tags,problem.training_suitability,problem.observation_dependency,problem.implementation_load,problem.knowledge_dependency,problem.interactive as i64,problem.output_only as i64,now]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn save_problem_set(conn: &mut Connection, input: &ProblemSetInput) -> Result<ProblemSet, String> {
    let now = chrono::Utc::now().timestamp();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let id = if let Some(id) = input.id {
        let changed = tx.execute("UPDATE problem_sets SET title=?,description=?,set_type=?,tag_visibility=?,source_set_id=?,source_url=?,updated_at=? WHERE id=?", params![input.title,input.description,input.set_type,input.tag_visibility,input.source_set_id,input.source_url,now,id]).map_err(|e| e.to_string())?;
        if changed == 0 { return Err("题单不存在".into()); }
        tx.execute("DELETE FROM problem_set_problems WHERE set_id=?", [id]).map_err(|e| e.to_string())?;
        id
    } else {
        tx.execute("INSERT INTO problem_sets(title,description,set_type,tag_visibility,source_set_id,source_url,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?)", params![input.title,input.description,input.set_type,input.tag_visibility,input.source_set_id,input.source_url,now,now]).map_err(|e| e.to_string())?;
        tx.last_insert_rowid()
    };
    for entry in &input.problems {
        upsert_problem(&tx, &entry.problem, now)?;
        tx.execute("INSERT INTO problem_set_problems(set_id,position,platform,problem_key,role,note) VALUES(?,?,?,?,?,?)", params![id,entry.position,entry.problem.platform,entry.problem.problem_key,entry.role,entry.note]).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    get_problem_set(conn, id)
}

pub fn list_problem_sets(conn: &Connection) -> Result<Vec<ProblemSet>, String> {
    let mut stmt = conn.prepare("SELECT id FROM problem_sets ORDER BY updated_at DESC,id DESC").map_err(|e| e.to_string())?;
    let ids = stmt.query_map([], |row| row.get::<_, i64>(0)).map_err(|e| e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e| e.to_string())?;
    ids.into_iter().map(|id| get_problem_set(conn, id)).collect()
}

pub fn get_problem_set(conn: &Connection, id: i64) -> Result<ProblemSet, String> {
    let mut set = conn.query_row("SELECT id,title,description,set_type,tag_visibility,source_set_id,source_url,created_at,updated_at FROM problem_sets WHERE id=?", [id], |row| Ok(ProblemSet { id:row.get(0)?,title:row.get(1)?,description:row.get(2)?,set_type:row.get(3)?,tag_visibility:row.get(4)?,source_set_id:row.get(5)?,source_url:row.get(6)?,created_at:row.get(7)?,updated_at:row.get(8)?,problems:Vec::new(),solved_keys:Vec::new() })).optional().map_err(|e| e.to_string())?.ok_or_else(|| "题单不存在".to_string())?;
    let mut stmt = conn.prepare("SELECT p.position,p.role,p.note,c.platform,c.problem_key,c.problem_id,c.name,c.url,c.difficulty,c.tags,c.training_suitability,c.observation_dependency,c.implementation_load,c.knowledge_dependency,c.interactive,c.output_only FROM problem_set_problems p JOIN canonical_problems c ON c.platform=p.platform AND c.problem_key=p.problem_key WHERE p.set_id=? ORDER BY p.position").map_err(|e| e.to_string())?;
    set.problems = stmt.query_map([id], |row| Ok(ProblemSetProblem { position:row.get(0)?,role:row.get(1)?,note:row.get(2)?,problem:row_problem(row,3)? })).map_err(|e| e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e| e.to_string())?;
    let mut solved_stmt = conn.prepare("SELECT DISTINCT p.platform,p.problem_key FROM problem_set_problems p JOIN solved_problem_keys s ON s.platform=p.platform AND s.problem_key=p.problem_key WHERE p.set_id=?").map_err(|e| e.to_string())?;
    set.solved_keys = solved_stmt.query_map([id], |row| Ok(format!("{}:{}", row.get::<_,String>(0)?, row.get::<_,String>(1)?))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e| e.to_string())?;
    Ok(set)
}

pub fn delete_problem_set(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("DELETE FROM problem_sets WHERE id=?", [id]).map_err(|e| e.to_string())?;
    Ok(())
}

pub fn is_problem_solved(conn: &Connection, platform: &str, problem_key: &str) -> Result<bool, String> {
    conn.query_row("SELECT EXISTS(SELECT 1 FROM solved_problem_keys WHERE platform=? AND problem_key=?)", params![platform,problem_key], |row| row.get(0)).map_err(|e| e.to_string())
}

pub fn create_training_match(conn: &mut Connection, set_id: Option<i64>, title: &str, mode: &str, tag_visibility: &str, min: f64, max: f64, duration: i64, problems: &[ProblemSetProblem]) -> Result<TrainingMatch, String> {
    let now = chrono::Utc::now().timestamp();
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    tx.execute("INSERT INTO training_matches(problem_set_id,title,mode,status,tag_visibility,target_solve_rate_min,target_solve_rate_max,duration_minutes,started_at,created_at) VALUES(?,?,?,'running',?,?,?,?,?,?)", params![set_id,title,mode,tag_visibility,min,max,duration,now,now]).map_err(|e| e.to_string())?;
    let id = tx.last_insert_rowid();
    for entry in problems {
        upsert_problem(&tx, &entry.problem, now)?;
        tx.execute("INSERT INTO training_match_problems(match_id,position,platform,problem_key,role,note) VALUES(?,?,?,?,?,?)", params![id,entry.position,entry.problem.platform,entry.problem.problem_key,entry.role,entry.note]).map_err(|e| e.to_string())?;
    }
    tx.commit().map_err(|e| e.to_string())?;
    get_training_match(conn, id)
}

fn refresh_training_problem_rows(conn: &Connection, id: i64) -> Result<(), String> {
    conn.execute("UPDATE training_match_problems SET solved=(EXISTS(SELECT 1 FROM training_solved_submissions s JOIN training_matches m ON m.id=training_match_problems.match_id WHERE s.platform=training_match_problems.platform AND s.problem_key=training_match_problems.problem_key AND s.epoch_second>=m.started_at AND (m.ended_at IS NULL OR s.epoch_second<=m.ended_at)) OR EXISTS(SELECT 1 FROM vp_submissions v JOIN training_matches m ON m.id=v.match_id WHERE v.match_id=training_match_problems.match_id AND v.platform=training_match_problems.platform AND v.problem_key=training_match_problems.problem_key AND v.verdict IN ('OK','AC') AND v.submitted_at>=m.started_at AND (m.ended_at IS NULL OR v.submitted_at<=m.ended_at))), solved_at=(SELECT MIN(epoch_second) FROM (SELECT s.epoch_second AS epoch_second FROM training_solved_submissions s JOIN training_matches m ON m.id=training_match_problems.match_id WHERE s.platform=training_match_problems.platform AND s.problem_key=training_match_problems.problem_key AND s.epoch_second>=m.started_at AND (m.ended_at IS NULL OR s.epoch_second<=m.ended_at) UNION ALL SELECT v.submitted_at FROM vp_submissions v JOIN training_matches m ON m.id=v.match_id WHERE v.match_id=training_match_problems.match_id AND v.platform=training_match_problems.platform AND v.problem_key=training_match_problems.problem_key AND v.verdict IN ('OK','AC') AND v.submitted_at>=m.started_at AND (m.ended_at IS NULL OR v.submitted_at<=m.ended_at))) WHERE match_id=? AND (SELECT status FROM training_matches WHERE id=?) IN ('running','paused','finished')", [id,id]).map_err(|e| e.to_string())?;
    Ok(())
}

/// A running VP expires at its stored start + duration + completed pauses,
/// even if the React timer was not mounted or the desktop app was closed.
fn expire_training_match_at(conn: &Connection, id: i64, now: i64) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let changed = tx.execute(
        "UPDATE training_matches SET status='finished',ended_at=started_at+duration_minutes*60+total_paused_seconds
         WHERE id=?1 AND status='running' AND started_at>0
           AND started_at+duration_minutes*60+total_paused_seconds<=?2",
        params![id,now],
    ).map_err(|e| e.to_string())?;
    if changed > 0 {
        refresh_training_problem_rows(&tx, id)?;
    }
    tx.commit().map_err(|e| e.to_string())
}

pub fn refresh_training_match(conn: &Connection, id: i64) -> Result<TrainingMatch, String> {
    let now = chrono::Utc::now().timestamp();
    expire_training_match_at(conn, id, now)?;
    refresh_training_problem_rows(conn, id)?;
    get_training_match_at(conn, id, now)
}

pub fn refresh_running_training_matches(conn: &Connection) -> Result<(), String> {
    let mut stmt = conn.prepare("SELECT id FROM training_matches WHERE status='running'").map_err(|e| e.to_string())?;
    let ids = stmt.query_map([], |row| row.get::<_, i64>(0)).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    drop(stmt);
    for id in ids { refresh_training_match(conn, id)?; }
    Ok(())
}

pub fn training_profile_markdown(conn: &Connection) -> Result<String, String> {
    let mut stmt = conn.prepare("SELECT platform,COUNT(DISTINCT problem_key),COUNT(DISTINCT CASE WHEN epoch_second>=? THEN problem_key END) FROM submissions GROUP BY platform ORDER BY platform").map_err(|e| e.to_string())?;
    let since = chrono::Utc::now().timestamp() - 90 * 86_400;
    let rows = stmt.query_map([since], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, i64>(2)?))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>, _>>().map_err(|e| e.to_string())?;
    drop(stmt);
    let mut output = String::from("# Profile\n\nLocal solved-problem summary. Difficulty systems remain platform-specific.\n\n| Platform | Career solved | Last 90 days |\n|---|---:|---:|\n");
    if rows.is_empty() { output.push_str("| No synced data | 0 | 0 |\n"); }
    for (platform, career, recent) in rows { output.push_str(&format!("| {platform} | {career} | {recent} |\n")); }
    output.push_str("\n## Knowledge profile\n\nScores are platform-specific estimates from solved history, not a guaranteed skill ranking. Use axes with at least 4 solved problems as tentative evidence; missing or sparse axes are unknown, not weaknesses. Keep a mix of familiar topics and targeted practice.\n\n| Platform | Axis | Solved evidence | Estimated score |\n|---|---|---:|---:|\n");
    let abilities = training_ability_buckets(conn)?;
    if abilities.iter().all(|bucket| bucket.count == 0) {
        output.push_str("| No tagged solved history | — | 0 | — |\n");
    } else {
        for bucket in abilities.into_iter().filter(|bucket| bucket.count > 0) {
            output.push_str(&format!("| {} | {} | {} | {} |\n", bucket.platform, bucket.axis, bucket.count, bucket.score));
        }
    }
    let mut match_stmt = conn.prepare("SELECT m.mode,COUNT(DISTINCT m.id),SUM(p.solved),COUNT(p.position) FROM training_matches m JOIN training_match_problems p ON p.match_id=m.id WHERE m.status='finished' GROUP BY m.mode ORDER BY m.mode").map_err(|e| e.to_string())?;
    let history = match_stmt.query_map([], |row| Ok((row.get::<_,String>(0)?,row.get::<_,i64>(1)?,row.get::<_,i64>(2)?,row.get::<_,i64>(3)?))).map_err(|e| e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    output.push_str("\n## Training history\n\n| Mode | Matches | Solved | Problems |\n|---|---:|---:|---:|\n");
    if history.is_empty() { output.push_str("| No finished matches | 0 | 0 | 0 |\n"); }
    for (mode, matches, solved, total) in history { output.push_str(&format!("| {mode} | {matches} | {solved} | {total} |\n")); }
    Ok(output)
}

pub fn training_ability_buckets(conn: &Connection) -> Result<Vec<KnowledgeBucket>, String> {
    let mut buckets = Vec::new();
    for platform in ["codeforces", "qoj"] {
        buckets.extend(super::knowledge_for_platform(conn, platform, None)?);
    }
    Ok(buckets)
}

pub fn finish_training_match(conn: &Connection, id: i64) -> Result<TrainingMatch, String> {
    finish_training_match_at(conn, id, chrono::Utc::now().timestamp())
}

fn finish_training_match_at(conn: &Connection, id: i64, now: i64) -> Result<TrainingMatch, String> {
    let existing = get_training_match_at(conn, id, now)?;
    if existing.status=="waiting" {return Err("尚未开始的比赛不能结束".into());}
    if existing.status=="finished" {return Ok(existing);}
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    tx.execute("UPDATE training_matches SET status='finished',ended_at=COALESCE(ended_at,?),total_paused_seconds=total_paused_seconds+CASE WHEN paused_at IS NOT NULL THEN MAX(0,?-paused_at) ELSE 0 END,paused_at=NULL WHERE id=?", params![now,now,id]).map_err(|e| e.to_string())?;
    // Commit the cutoff before calculating which submissions belong to this VP.
    refresh_training_problem_rows(&tx, id)?;
    tx.commit().map_err(|e| e.to_string())?;
    get_training_match_at(conn, id, now)
}

pub fn delete_training_match(conn: &Connection, id: i64) -> Result<(), String> {
    let changed = conn.execute("DELETE FROM training_matches WHERE id=?", [id]).map_err(|e| e.to_string())?;
    if changed == 0 { return Err("训练记录不存在".into()); }
    Ok(())
}

pub fn list_training_matches(conn: &Connection) -> Result<Vec<TrainingMatch>, String> {
    let mut stmt = conn.prepare("SELECT id FROM training_matches ORDER BY started_at DESC,id DESC").map_err(|e| e.to_string())?;
    let ids = stmt.query_map([], |row| row.get::<_,i64>(0)).map_err(|e| e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e| e.to_string())?;
    drop(stmt);
    let now = chrono::Utc::now().timestamp();
    ids.into_iter().map(|id| get_training_match_at(conn,id,now)).collect()
}

pub fn get_training_match(conn: &Connection, id: i64) -> Result<TrainingMatch, String> {
    get_training_match_at(conn, id, chrono::Utc::now().timestamp())
}

fn get_training_match_at(conn: &Connection, id: i64, now: i64) -> Result<TrainingMatch, String> {
    expire_training_match_at(conn, id, now)?;
    let mut item = conn.query_row("SELECT id,problem_set_id,title,mode,status,tag_visibility,target_solve_rate_min,target_solve_rate_max,duration_minutes,started_at,ended_at,created_at,contest_id,scheduled_start_at,paused_at,total_paused_seconds,general_note,countdown_seconds FROM training_matches WHERE id=?", [id], |row| Ok(TrainingMatch { id:row.get(0)?,problem_set_id:row.get(1)?,title:row.get(2)?,mode:row.get(3)?,status:row.get(4)?,tag_visibility:row.get(5)?,target_solve_rate_min:row.get(6)?,target_solve_rate_max:row.get(7)?,duration_minutes:row.get(8)?,started_at:row.get(9)?,ended_at:row.get(10)?,created_at:row.get(11)?,contest_id:row.get(12)?,scheduled_start_at:row.get(13)?,paused_at:row.get(14)?,total_paused_seconds:row.get(15)?,general_note:row.get(16)?,countdown_seconds:row.get(17)?,problems:Vec::new() })).optional().map_err(|e| e.to_string())?.ok_or_else(|| "训练赛不存在".to_string())?;
    let mut stmt=conn.prepare("SELECT p.position,p.role,p.note,p.solved,p.solved_at,c.platform,c.problem_key,c.problem_id,c.name,c.url,c.difficulty,c.tags,c.training_suitability,c.observation_dependency,c.implementation_load,c.knowledge_dependency,c.interactive,c.output_only,p.solution_note FROM training_match_problems p JOIN canonical_problems c ON c.platform=p.platform AND c.problem_key=p.problem_key WHERE p.match_id=? ORDER BY p.position").map_err(|e|e.to_string())?;
    item.problems=stmt.query_map([id],|row|Ok(TrainingMatchProblem{position:row.get(0)?,role:row.get(1)?,note:row.get(2)?,solved:row.get::<_,i64>(3)?!=0,solved_at:row.get(4)?,problem:row_problem(row,5)?,solution_note:row.get(18)?})).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    Ok(item)
}

pub fn save_contest(conn: &Connection, input: &ContestInput) -> Result<Contest, String> {
    if input.title.trim().is_empty() || input.problems.is_empty() { return Err("比赛需要名称和至少一道题".into()); }
    if input.duration_minutes < 15 || input.duration_minutes > 480 { return Err("比赛时长必须在 15–480 分钟之间".into()); }
    let now = chrono::Utc::now().timestamp();
    let json = serde_json::to_string(&input.problems).map_err(|e| e.to_string())?;
    let id = if let Some(id) = input.id {
        let changed = conn.execute("UPDATE contests SET title=?,description=?,origin=?,source_set_id=?,mode=?,duration_minutes=?,tag_visibility=?,target_solve_rate_min=?,target_solve_rate_max=?,problems_json=?,updated_at=? WHERE id=?",params![input.title.trim(),input.description,input.origin,input.source_set_id,input.mode,input.duration_minutes,input.tag_visibility,input.target_solve_rate_min,input.target_solve_rate_max,json,now,id]).map_err(|e|e.to_string())?;
        if changed == 0 { return Err("比赛不存在".into()); }
        id
    } else {
        conn.execute("INSERT INTO contests(title,description,origin,source_set_id,mode,duration_minutes,tag_visibility,target_solve_rate_min,target_solve_rate_max,problems_json,created_at,updated_at) VALUES(?,?,?,?,?,?,?,?,?,?,?,?)",params![input.title.trim(),input.description,input.origin,input.source_set_id,input.mode,input.duration_minutes,input.tag_visibility,input.target_solve_rate_min,input.target_solve_rate_max,json,now,now]).map_err(|e|e.to_string())?;
        conn.last_insert_rowid()
    };
    get_contest(conn,id)
}

pub fn get_contest(conn: &Connection,id:i64)->Result<Contest,String>{
    let (mut item,json):(Contest,String)=conn.query_row("SELECT id,title,description,origin,source_set_id,mode,duration_minutes,tag_visibility,target_solve_rate_min,target_solve_rate_max,created_at,updated_at,problems_json FROM contests WHERE id=?",[id],|row|Ok((Contest{id:row.get(0)?,title:row.get(1)?,description:row.get(2)?,origin:row.get(3)?,source_set_id:row.get(4)?,mode:row.get(5)?,duration_minutes:row.get(6)?,tag_visibility:row.get(7)?,target_solve_rate_min:row.get(8)?,target_solve_rate_max:row.get(9)?,created_at:row.get(10)?,updated_at:row.get(11)?,problems:Vec::new()},row.get(12)?))).optional().map_err(|e|e.to_string())?.ok_or_else(||"比赛不存在".to_string())?;
    item.problems=serde_json::from_str(&json).map_err(|e|format!("比赛题目数据无效：{e}"))?;
    Ok(item)
}

pub fn list_contests(conn:&Connection)->Result<Vec<Contest>,String>{
    let mut stmt=conn.prepare("SELECT id FROM contests ORDER BY updated_at DESC,id DESC").map_err(|e|e.to_string())?;
    let ids=stmt.query_map([],|row|row.get::<_,i64>(0)).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    ids.into_iter().map(|id|get_contest(conn,id)).collect()
}

pub fn delete_contest(conn:&Connection,id:i64)->Result<(),String>{
    if conn.execute("DELETE FROM contests WHERE id=?",[id]).map_err(|e|e.to_string())? == 0 { return Err("比赛不存在".into()); }
    Ok(())
}

pub fn queue_contest(conn:&mut Connection,id:i64,countdown_seconds:i64)->Result<TrainingMatch,String>{
    let contest=get_contest(conn,id)?;
    if !(0..=7200).contains(&countdown_seconds) { return Err("倒计时须在 0 秒到 120 分钟之间".into()); }
    let now=chrono::Utc::now().timestamp();
    let tx=conn.transaction().map_err(|e|e.to_string())?;
    tx.execute("INSERT INTO training_matches(problem_set_id,title,mode,status,tag_visibility,target_solve_rate_min,target_solve_rate_max,duration_minutes,started_at,created_at,contest_id,countdown_seconds) VALUES(?,?,?,'waiting',?,?,?,?,0,?,?,?)",params![contest.source_set_id,contest.title,contest.mode,contest.tag_visibility,contest.target_solve_rate_min,contest.target_solve_rate_max,contest.duration_minutes,now,id,countdown_seconds]).map_err(|e|e.to_string())?;
    let match_id=tx.last_insert_rowid();
    for (position,entry) in contest.problems.iter().enumerate(){
        upsert_problem(&tx,&entry.problem,now)?;
        tx.execute("INSERT INTO training_match_problems(match_id,position,platform,problem_key,role,note) VALUES(?,?,?,?,?,?)",params![match_id,position as i64,entry.problem.platform,entry.problem.problem_key,entry.role,entry.note]).map_err(|e|e.to_string())?;
    }
    tx.commit().map_err(|e|e.to_string())?;
    get_training_match(conn,match_id)
}

pub fn start_vp(conn:&Connection,id:i64)->Result<TrainingMatch,String>{
    let now=chrono::Utc::now().timestamp();
    let (status, scheduled, countdown): (String, Option<i64>, i64) = conn.query_row("SELECT status,scheduled_start_at,countdown_seconds FROM training_matches WHERE id=?",[id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).map_err(|e|e.to_string())?;
    if status != "waiting" { return Err("比赛已开始或不存在".into()); }
    if scheduled.is_none() && countdown > 0 {
        conn.execute("UPDATE training_matches SET scheduled_start_at=? WHERE id=? AND status='waiting'",params![now+countdown,id]).map_err(|e|e.to_string())?;
        return get_training_match(conn,id);
    }
    let changed=conn.execute("UPDATE training_matches SET status='running',started_at=? WHERE id=? AND status='waiting' AND COALESCE(scheduled_start_at,0)<=?",params![now,id,now]).map_err(|e|e.to_string())?;
    if changed==0 { return Err("比赛未到开始时间，或已开始".into()); }
    get_training_match(conn,id)
}

pub fn schedule_vp(conn:&Connection,id:i64,countdown_seconds:i64)->Result<TrainingMatch,String>{
    if !(0..=7200).contains(&countdown_seconds) {return Err("倒计时须在 0 秒到 120 分钟之间".into());}
    if conn.execute("UPDATE training_matches SET countdown_seconds=? WHERE id=? AND status='waiting' AND scheduled_start_at IS NULL",params![countdown_seconds,id]).map_err(|e|e.to_string())? == 0 {return Err("只有尚未开始倒计时的 VP 可以设置秒数".into());}
    get_training_match(conn,id)
}

pub fn pause_vp(conn:&Connection,id:i64)->Result<TrainingMatch,String>{
    pause_vp_at(conn, id, chrono::Utc::now().timestamp())
}

fn pause_vp_at(conn:&Connection,id:i64,now:i64)->Result<TrainingMatch,String>{
    expire_training_match_at(conn, id, now)?;
    if conn.execute("UPDATE training_matches SET status='paused',paused_at=? WHERE id=? AND status='running'",params![now,id]).map_err(|e|e.to_string())? == 0 {return Err("只有进行中的 VP 可以暂停".into());}
    get_training_match_at(conn,id,now)
}

pub fn resume_vp(conn:&Connection,id:i64)->Result<TrainingMatch,String>{
    resume_vp_at(conn, id, chrono::Utc::now().timestamp())
}

fn resume_vp_at(conn:&Connection,id:i64,now:i64)->Result<TrainingMatch,String>{
    if conn.execute("UPDATE training_matches SET status='running',total_paused_seconds=total_paused_seconds+MAX(0,?-paused_at),paused_at=NULL WHERE id=? AND status='paused'",params![now,id]).map_err(|e|e.to_string())? == 0 {return Err("只有暂停中的 VP 可以继续".into());}
    get_training_match_at(conn,id,now)
}

pub fn save_vp_note(conn:&Connection,id:i64,position:Option<i64>,note:&str)->Result<TrainingMatch,String>{
    if let Some(position)=position {conn.execute("UPDATE training_match_problems SET solution_note=? WHERE match_id=? AND position=?",params![note,id,position]).map_err(|e|e.to_string())?;}
    else {conn.execute("UPDATE training_matches SET general_note=? WHERE id=?",params![note,id]).map_err(|e|e.to_string())?;}
    get_training_match(conn,id)
}

pub fn save_vp_submissions(conn:&mut Connection,id:i64,items:&[VpSubmission])->Result<(),String>{
    let tx=conn.transaction().map_err(|e|e.to_string())?;
    for item in items { tx.execute("INSERT OR REPLACE INTO vp_submissions(match_id,platform,problem_key,submitted_at,verdict,source_url) VALUES(?,?,?,?,?,?)",params![id,item.platform,item.problem_key,item.submitted_at,item.verdict,item.source_url]).map_err(|e|e.to_string())?; }
    tx.commit().map_err(|e|e.to_string())?;
    Ok(())
}

pub fn list_vp_submissions(conn:&Connection,id:i64)->Result<Vec<VpSubmission>,String>{
    expire_training_match_at(conn, id, chrono::Utc::now().timestamp())?;
    let mut stmt=conn.prepare("SELECT v.platform,v.problem_key,v.submitted_at,v.verdict,v.source_url FROM vp_submissions v
        JOIN training_matches m ON m.id=v.match_id WHERE v.match_id=? AND v.submitted_at>=m.started_at
        AND (m.ended_at IS NULL OR v.submitted_at<=m.ended_at) ORDER BY v.submitted_at").map_err(|e|e.to_string())?;
    let submissions=stmt.query_map([id],|row|Ok(VpSubmission{platform:row.get(0)?,problem_key:row.get(1)?,submitted_at:row.get(2)?,verdict:row.get(3)?,source_url:row.get(4)?})).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    Ok(submissions)
}

pub fn bind_vp_code(conn:&mut Connection,id:i64,position:i64,name:&str,content:&[u8])->Result<(),String>{
    let item=get_training_match(conn,id)?;
    if item.status!="finished" {return Err("比赛结束后才能绑定本地代码".into());}
    if !item.problems.iter().any(|p|p.position==position){return Err("题目不存在".into());}
    let tx=conn.transaction().map_err(|e|e.to_string())?;
    tx.execute("DELETE FROM vp_code_files WHERE match_id=? AND position=?",params![id,position]).map_err(|e|e.to_string())?;
    tx.execute("INSERT INTO vp_code_files(match_id,position,name,content) VALUES(?,?,?,?)",params![id,position,name,content]).map_err(|e|e.to_string())?;
    tx.commit().map_err(|e|e.to_string())?;
    Ok(())
}

pub fn delete_vp_code(conn:&Connection,id:i64,position:i64)->Result<(),String>{
    if conn.execute("DELETE FROM vp_code_files WHERE match_id=? AND position=?",params![id,position]).map_err(|e|e.to_string())? == 0 {return Err("此题没有已绑定的代码".into());}
    Ok(())
}

pub fn list_vp_code(conn:&Connection,id:i64)->Result<Vec<(i64,String,Vec<u8>)>,String>{
    let mut stmt=conn.prepare("SELECT position,name,content FROM vp_code_files WHERE match_id=? ORDER BY position,id").map_err(|e|e.to_string())?;
    let files=stmt.query_map([id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    Ok(files)
}

pub fn list_vp_code_names(conn:&Connection,id:i64)->Result<Vec<(i64,String)>,String>{
    let mut stmt=conn.prepare("SELECT position,name FROM vp_code_files WHERE match_id=? ORDER BY position,id").map_err(|e|e.to_string())?;
    let files=stmt.query_map([id],|row|Ok((row.get(0)?,row.get(1)?))).map_err(|e|e.to_string())?.collect::<Result<Vec<_>,_>>().map_err(|e|e.to_string())?;
    Ok(files)
}

#[cfg(test)]
mod nowcoder_identity_tests {
    use super::*;

    fn connection() -> Connection {
        crate::db::open(std::path::Path::new(":memory:")).unwrap()
    }

    fn problem(platform: &str, key: &str, position: i64) -> ProblemSetProblem {
        serde_json::from_value(serde_json::json!({
            "position": position,
            "problem": { "platform": platform, "problemKey": key, "name": "Bingbong的奇偶世界" }
        })).unwrap()
    }

    fn submission(conn: &Connection, platform: &str, key: &str, epoch: i64) {
        conn.execute(
            "INSERT INTO submissions(platform,submission_id,problem_key,problem_name,epoch_second) VALUES(?,?,?,?,?)",
            params![platform,format!("{platform}-{key}-{epoch}"),key,"Bingbong的奇偶世界",epoch],
        ).unwrap();
    }

    fn aliases(conn: &Connection) {
        save_nowcoder_problem_aliases(conn, "269161", &[
            "78807/D".into(), "99999/A".into(), "6c9ea8c67e2d4feb931dd28727cc80a7".into(),
        ]).unwrap();
    }

    #[test]
    fn existing_set_gains_completion_from_verified_alias_without_reimport() {
        let mut conn = connection();
        submission(&conn, "nowcoder", "269161", 100);
        let input = ProblemSetInput {
            id: None, title: "专题".into(), description: String::new(), set_type: "static".into(),
            tag_visibility: "after_ac".into(), source_set_id: None, source_url: None,
            problems: vec![problem("nowcoder", "78807/D", 0), problem("nowcoder", "78807/E", 1), problem("qoj", "78807/D", 2)],
        };
        let set = save_problem_set(&mut conn, &input).unwrap();
        assert!(set.solved_keys.is_empty());
        aliases(&conn);
        let updated = get_problem_set(&conn, set.id).unwrap();
        assert_eq!(updated.solved_keys, vec!["nowcoder:78807/D"]);
        assert_eq!(updated.problems[0].problem.problem_key, "78807/D");
        assert!(!is_problem_solved(&conn, "nowcoder", "78807/E").unwrap());
        assert!(!is_problem_solved(&conn, "qoj", "269161").unwrap());
    }

    #[test]
    fn aliases_match_both_directions_and_inventory_without_crossing_platforms() {
        let conn = connection();
        aliases(&conn);
        submission(&conn, "nowcoder", "78807/D", 100);
        submission(&conn, "qoj", "42", 100);
        assert!(is_problem_solved(&conn, "nowcoder", "269161").unwrap());
        assert!(is_problem_solved(&conn, "nowcoder", "99999/A").unwrap());
        assert!(is_problem_solved(&conn, "nowcoder", "6c9ea8c67e2d4feb931dd28727cc80a7").unwrap());
        assert!(is_problem_solved(&conn, "qoj", "42").unwrap());
        assert!(!is_problem_solved(&conn, "qoj", "99999/A").unwrap());
        conn.execute("DELETE FROM submissions WHERE platform='nowcoder'", []).unwrap();
        assert!(!is_problem_solved(&conn, "nowcoder", "269161").unwrap());
        conn.execute("INSERT INTO solved_inventory(platform,account,problem_key,updated_at) VALUES('nowcoder','user','99999/A',100)", []).unwrap();
        assert!(is_problem_solved(&conn, "nowcoder", "78807/D").unwrap());
        assert!(is_problem_solved(&conn, "nowcoder", "269161").unwrap());
        assert!(!is_problem_solved(&conn, "nowcoder", "42").unwrap());
    }

    #[test]
    fn conflicting_or_invalid_alias_batches_leave_no_partial_mapping() {
        let conn = connection();
        aliases(&conn);
        aliases(&conn); // Repeated resolutions are idempotent.
        assert!(save_nowcoder_problem_aliases(&conn, "123", &["12345/A".into(), "78807/D".into()]).is_err());
        assert!(!has_nowcoder_problem_alias(&conn, "12345/A").unwrap());
        assert!(!has_nowcoder_problem_alias(&conn, "123").unwrap());
        assert!(save_nowcoder_problem_aliases(&conn, "269161", &["12345/B".into(), "10862087".into()]).is_err());
        assert!(!has_nowcoder_problem_alias(&conn, "12345/B").unwrap());
        assert!(has_nowcoder_problem_alias(&conn, "78807/D").unwrap());
        submission(&conn, "nowcoder", "123", 100);
        assert!(!is_problem_solved(&conn, "nowcoder", "78807/D").unwrap());
    }

    #[test]
    fn aliased_training_submissions_keep_original_time_bounds_and_first_ac() {
        let mut conn = connection();
        aliases(&conn);
        let training = create_training_match(&mut conn, None, "VP", "balanced", "after_ac", 0.5, 0.7, 120,
            &[problem("nowcoder", "78807/D", 0)]).unwrap();
        conn.execute("UPDATE training_matches SET started_at=100,ended_at=200,status='finished' WHERE id=?", [training.id]).unwrap();
        submission(&conn, "nowcoder", "269161", 99);
        submission(&conn, "nowcoder", "99999/A", 201);
        assert!(!refresh_training_match(&conn, training.id).unwrap().problems[0].solved);
        submission(&conn, "nowcoder", "269161", 200);
        assert_eq!(refresh_training_match(&conn, training.id).unwrap().problems[0].solved_at, Some(200));
        submission(&conn, "nowcoder", "99999/A", 100);
        let updated = refresh_training_match(&conn, training.id).unwrap();
        assert!(updated.problems[0].solved);
        assert_eq!(updated.problems[0].solved_at, Some(100));
    }
}

#[cfg(test)]
mod vp_deadline_tests {
    use super::*;

    fn fixture() -> (Connection, i64) {
        let conn = crate::db::open(std::path::Path::new(":memory:")).unwrap();
        conn.execute("INSERT INTO training_matches(title,mode,status,target_solve_rate_min,target_solve_rate_max,duration_minutes,started_at,created_at) VALUES('Synthetic VP','balanced','running',0.5,0.7,15,1000,1000)", []).unwrap();
        let id = conn.last_insert_rowid();
        conn.execute("INSERT INTO canonical_problems(platform,problem_key,updated_at) VALUES('codeforces','1:A',1000)", []).unwrap();
        conn.execute("INSERT INTO training_match_problems(match_id,position,platform,problem_key,role) VALUES(?,0,'codeforces','1:A','Core')", [id]).unwrap();
        (conn, id)
    }

    fn local_ac(conn: &Connection, epoch: i64) {
        conn.execute("INSERT INTO submissions(platform,submission_id,problem_key,epoch_second) VALUES('codeforces',?,'1:A',?)", params![format!("s-{epoch}"), epoch]).unwrap();
    }

    #[test]
    fn vp_expires_on_read_without_frontend_timer_and_excludes_late_submissions() {
        let (conn, id) = fixture();
        local_ac(&conn, 2100);
        conn.execute("INSERT INTO vp_submissions(match_id,platform,problem_key,submitted_at,verdict,source_url) VALUES(?,'codeforces','1:A',2100,'OK','synthetic')", [id]).unwrap();
        assert_eq!(get_training_match_at(&conn,id,1899).unwrap().status, "running");
        let item = get_training_match_at(&conn,id,2200).unwrap();
        assert_eq!(item.status, "finished");
        assert_eq!(item.ended_at, Some(1900));
        assert!(!item.problems[0].solved);
        assert!(list_vp_submissions(&conn,id).unwrap().is_empty());
        // Late-discovered but in-time submission still counts.
        local_ac(&conn, 1900);
        let after = refresh_training_match(&conn,id).unwrap();
        assert_eq!(after.problems[0].solved_at, Some(1900));
        // Personal submissions remain intact.
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM submissions", [], |row| row.get(0)).unwrap();
        assert_eq!(count,2);
    }

    #[test]
    fn vp_early_finish_uses_manual_cutoff_before_refreshing() {
        let (conn,id) = fixture();
        local_ac(&conn, 1201);
        let item = finish_training_match_at(&conn,id,1200).unwrap();
        assert_eq!(item.ended_at, Some(1200));
        assert!(!item.problems[0].solved);
        assert_eq!(finish_training_match_at(&conn,id,2500).unwrap().ended_at, Some(1200));
    }

    #[test]
    fn vp_pause_resume_extends_deadline_and_expired_match_cannot_pause() {
        let (conn,id) = fixture();
        assert_eq!(pause_vp_at(&conn,id,1500).unwrap().status, "paused");
        assert_eq!(get_training_match_at(&conn,id,3000).unwrap().status, "paused");
        let resumed=resume_vp_at(&conn,id,3000).unwrap();
        assert_eq!(resumed.total_paused_seconds,1500);
        assert_eq!(get_training_match_at(&conn,id,3399).unwrap().status, "running");
        assert!(pause_vp_at(&conn,id,3400).is_err());
        assert_eq!(get_training_match_at(&conn,id,3500).unwrap().ended_at,Some(3400));
    }

    #[test]
    fn vp_waiting_is_not_expired_and_manual_finish_while_paused_keeps_elapsed_pause() {
        let (conn,id) = fixture();
        conn.execute("UPDATE training_matches SET status='waiting',started_at=0 WHERE id=?", [id]).unwrap();
        assert_eq!(get_training_match_at(&conn,id,3000).unwrap().status,"waiting");
        assert!(finish_training_match_at(&conn,id,3000).is_err());
        conn.execute("UPDATE training_matches SET status='running',started_at=1000 WHERE id=?", [id]).unwrap();
        pause_vp_at(&conn,id,1500).unwrap();
        let item=finish_training_match_at(&conn,id,3000).unwrap();
        assert_eq!(item.ended_at,Some(3000));
        assert_eq!(item.total_paused_seconds,1500);
    }
}
