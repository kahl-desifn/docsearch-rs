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
    id      INTEGER PRIMARY KEY,
    path    TEXT NOT NULL UNIQUE,
    title   TEXT NOT NULL,
    body    TEXT NOT NULL,
    bytes   INTEGER NOT NULL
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
        let mut insert_doc =
            tx.prepare("INSERT INTO docs(path, title, body, bytes) VALUES (?1, ?2, ?3, ?4)")?;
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
            let norm = normalize::fold(&format!("{} {}", extracted.title, extracted.body));
            insert_doc.execute(params![
                display,
                extracted.title,
                extracted.body,
                raw.len() as i64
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
pub fn fuzzy(conn: &Connection, query: &str, limit: usize) -> Result<Vec<Hit>> {
    let needle: String = normalize::fold(query)
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if needle.is_empty() {
        return Ok(Vec::new());
    }
    let terms = normalize::terms(query);
    let mut stmt = conn.prepare("SELECT path, title, body FROM docs")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
        ))
    })?;
    let mut scored: Vec<(f64, Hit)> = Vec::new();
    for row in rows {
        let (path, title, body) = row?;
        let folded_title = normalize::fold(&title);
        let folded_body = normalize::fold(&body);
        let title_match = subsequence_score(&folded_title, &needle).unwrap_or(0.0);
        let covered = terms
            .iter()
            .filter(|term| folded_body.contains(term.as_str()))
            .count();
        let all_terms = !terms.is_empty() && covered == terms.len();
        // A loose subsequence of a long title is noise, so a hit has to earn its
        // place: a close title match, or every query term present in the body.
        if title_match < 0.5 && !all_terms {
            continue;
        }
        let score = title_match * 3.0
            + covered as f64
            + if folded_title.contains(&needle) {
                5.0
            } else {
                0.0
            };
        if score <= 0.0 {
            continue;
        }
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
