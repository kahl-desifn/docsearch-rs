//! The SQLite FTS5 index: build it from a tree, query it.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rusqlite::{params, Connection};

use crate::extract::{self, Kind};
use crate::normalize;

/// One search hit.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Hit {
    pub path: String,
    pub title: String,
    pub snippet: String,
    pub score: f64,
    pub fuzzy: bool,
}

/// How the last index run went.
#[derive(Debug, Clone, serde::Serialize)]
pub struct IndexStats {
    pub files_seen: u64,
    pub files_indexed: u64,
    pub skipped: u64,
    pub bytes: u64,
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS docs(
    id         INTEGER PRIMARY KEY,
    path       TEXT NOT NULL UNIQUE,
    title      TEXT NOT NULL,
    body       TEXT NOT NULL,
    bytes      INTEGER NOT NULL,
    norm_title TEXT NOT NULL DEFAULT '',
    norm_body  TEXT NOT NULL DEFAULT ''
);
CREATE VIRTUAL TABLE IF NOT EXISTS docs_fts USING fts5(
    path UNINDEXED, title, body, norm,
    tokenize = \"unicode61 remove_diacritics 2\"
);
";

/// Open (or create) an index at `path`.
pub fn open(path: &Path) -> Result<Connection> {
    let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
    conn.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
    let has_norm = conn
        .prepare("PRAGMA table_info(docs)")?
        .query_map([], |row| row.get::<_, String>(1))?
        .filter_map(Result::ok)
        .any(|name| name == "norm_body");
    if !has_norm {
        // The index is derived data: an older layout is dropped, not migrated.
        conn.execute_batch("DROP TABLE IF EXISTS docs; DROP TABLE IF EXISTS docs_fts;")?;
    }
    conn.execute_batch(SCHEMA)?;
    Ok(conn)
}

/// Walk `root` and rebuild the index. Existing rows are replaced.
pub fn build(conn: &mut Connection, root: &Path) -> Result<IndexStats> {
    let mut stats = IndexStats {
        files_seen: 0,
        files_indexed: 0,
        skipped: 0,
        bytes: 0,
    };
    let mut files = Vec::new();
    collect(root, &mut files, &mut stats)?;
    files.sort();
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM docs", [])?;
    tx.execute("DELETE FROM docs_fts", [])?;
    {
        let mut insert_doc = tx.prepare(
            "INSERT INTO docs(path, title, body, bytes, norm_title, norm_body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        )?;
        let mut insert_fts =
            tx.prepare("INSERT INTO docs_fts(path, title, body, norm) VALUES (?1, ?2, ?3, ?4)")?;
        for (path, kind) in &files {
            let Ok(raw) = std::fs::read_to_string(path) else {
                stats.skipped += 1;
                continue;
            };
            let fallback = path.file_stem().map_or_else(
                || path.display().to_string(),
                |s| s.to_string_lossy().to_string(),
            );
            let extracted = extract::extract(*kind, &raw, &fallback);
            if extracted.body.trim().is_empty() {
                stats.skipped += 1;
                continue;
            }
            let display = path.display().to_string();
            let norm_title = normalize::fold(&extracted.title);
            let norm_body = normalize::fold(&extracted.body);
            let norm = format!("{norm_title} {norm_body}");
            insert_doc.execute(params![
                display,
                extracted.title,
                extracted.body,
                raw.len() as i64,
                norm_title,
                norm_body
            ])?;
            insert_fts.execute(params![display, extracted.title, extracted.body, norm])?;
            stats.files_indexed += 1;
            stats.bytes += raw.len() as u64;
        }
    }
    tx.commit()?;
    Ok(stats)
}

fn collect(dir: &Path, out: &mut Vec<(PathBuf, Kind)>, stats: &mut IndexStats) -> Result<()> {
    let entries = std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))?;
    for entry in entries {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "target" || name == "node_modules" {
            continue;
        }
        let meta = entry.metadata()?;
        if meta.is_dir() {
            collect(&path, out, stats)?;
        } else if let Some(kind) = Kind::from_path(&path) {
            stats.files_seen += 1;
            out.push((path, kind));
        }
    }
    Ok(())
}

/// FTS5 query for a user string: every term quoted, prefix-matched, ANDed.
fn fts_query(query: &str) -> Option<String> {
    let terms = normalize::terms(query);
    if terms.is_empty() {
        return None;
    }
    let parts: Vec<String> = terms
        .iter()
        .map(|term| format!("(title:\"{term}\"* OR body:\"{term}\"* OR norm:\"{term}\"*)"))
        .collect();
    Some(parts.join(" AND "))
}

/// Search the index. Falls back to a fuzzy scan when FTS finds nothing.
pub fn search(conn: &Connection, query: &str, limit: usize) -> Result<Vec<Hit>> {
    let mut hits = Vec::new();
    if let Some(match_expr) = fts_query(query) {
        let mut stmt = conn.prepare(
            "SELECT path, title, snippet(docs_fts, 2, '«', '»', ' … ', 14), bm25(docs_fts)
             FROM docs_fts WHERE docs_fts MATCH ?1 ORDER BY bm25(docs_fts) LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![match_expr, limit as i64], |row| {
            Ok(Hit {
                path: row.get(0)?,
                title: row.get(1)?,
                snippet: row.get(2)?,
                score: row.get::<_, f64>(3)?,
                fuzzy: false,
            })
        })?;
        for row in rows {
            hits.push(row?);
        }
    }
    if hits.is_empty() {
        hits = fuzzy(conn, query, limit)?;
    }
    Ok(hits)
}

/// Rank documents by how well their title matches the query as a subsequence,
/// then by how many query terms appear in the body at all.
///
/// The folded text is stored at index time, so a query never re-folds the
/// corpus, and the SQL prefilter keeps the scan to documents that mention a term.
pub fn fuzzy(conn: &Connection, query: &str, limit: usize) -> Result<Vec<Hit>> {
    let terms = normalize::terms(query);
    let needle: String = normalize::fold(query)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if needle.is_empty() || terms.is_empty() {
        return Ok(Vec::new());
    }

    // Two cheap passes build the candidate set: titles are short, so every one
    // is compared; bodies are only read for documents that mention a term, and
    // for the few title candidates.
    let mut candidates: std::collections::BTreeMap<String, (String, String, String, String)> =
        std::collections::BTreeMap::new();
    let mut stmt = conn.prepare("SELECT path, title, norm_title FROM docs")?;
    let titles = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    for row in titles {
        let (path, title, norm_title) = row?;
        if subsequence_score(&norm_title, &needle).unwrap_or(0.0) >= 0.5 {
            candidates.insert(path, (title, norm_title, String::new(), String::new()));
        }
    }

    let likes: Vec<String> = terms
        .iter()
        .map(|_| "norm_body LIKE ?".to_string())
        .collect();
    let sql = format!(
        "SELECT path, title, norm_title, norm_body, body FROM docs WHERE {}",
        likes.join(" OR ")
    );
    let patterns: Vec<String> = terms.iter().map(|term| format!("%{term}%")).collect();
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(patterns.iter()), |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, String>(4)?,
        ))
    })?;
    for row in rows {
        let (path, title, norm_title, norm_body, body) = row?;
        candidates.insert(path, (title, norm_title, norm_body, body));
    }

    let mut scored: Vec<(f64, Hit)> = Vec::new();
    for (path, (title, norm_title, norm_body, body)) in candidates {
        let (norm_body, body) = if norm_body.is_empty() {
            conn.query_row(
                "SELECT norm_body, body FROM docs WHERE path = ?1",
                params![path],
                |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)),
            )?
        } else {
            (norm_body, body)
        };
        let title_match = subsequence_score(&norm_title, &needle).unwrap_or(0.0);
        let covered = terms
            .iter()
            .filter(|term| norm_body.contains(term.as_str()))
            .count();
        let all_terms = covered == terms.len();
        // A loose subsequence of a long title is noise, so a hit has to earn its
        // place: a close title match, or every query term present in the body.
        if title_match < 0.5 && !all_terms {
            continue;
        }
        let exact = if norm_title.contains(&needle) {
            5.0
        } else {
            0.0
        };
        let score = title_match * 3.0 + covered as f64 + exact;
        let snippet = first_matching_window(&body, &terms, 160);
        scored.push((
            score,
            Hit {
                path,
                title,
                snippet,
                score,
                fuzzy: true,
            },
        ));
    }
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.truncate(limit);
    Ok(scored.into_iter().map(|(_, hit)| hit).collect())
}

/// 1.0 for an exact substring, less the more characters are skipped.
fn subsequence_score(haystack: &str, needle: &str) -> Option<f64> {
    if haystack.contains(needle) {
        return Some(1.0);
    }
    let hay: Vec<char> = haystack.chars().collect();
    let mut i = 0;
    let mut skipped = 0;
    for n in needle.chars() {
        let mut found = false;
        while i < hay.len() {
            if hay[i] == n {
                found = true;
                i += 1;
                break;
            }
            skipped += 1;
            i += 1;
        }
        if !found {
            return None;
        }
    }
    Some(1.0 - (skipped as f64 / (hay.len().max(1) as f64)))
}

fn first_matching_window(body: &str, terms: &[String], width: usize) -> String {
    let folded = normalize::fold(body);
    let start = terms
        .iter()
        .filter_map(|term| folded.find(term.as_str()))
        .min()
        .unwrap_or(0);
    // Folding keeps character order, so counting folded characters maps the
    // hit back to a position in the original text.
    let char_start = folded[..start.min(folded.len())].chars().count();
    let chars: Vec<char> = body.chars().collect();
    let from = char_start.saturating_sub(width / 4);
    let to = (from + width).min(chars.len());
    let window: String = chars[from..to].iter().collect();
    window.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Number of indexed documents.
pub fn count(conn: &Connection) -> Result<i64> {
    Ok(conn.query_row("SELECT count(*) FROM docs", [], |row| row.get(0))?)
}
