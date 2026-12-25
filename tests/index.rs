//! End-to-end over a real directory: index it, then search it.

use std::path::{Path, PathBuf};

use docsearch_rs::{index, server};

/// Each test gets its own directory: they run in parallel, and a shared one
/// meant one test deleting the corpus another was still reading.
fn scratch(label: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    std::env::temp_dir().join(format!("docsearch-{}-{label}-{nanos}", std::process::id()))
}

fn corpus(label: &str) -> PathBuf {
    let root = scratch(label);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("guide")).unwrap();
    std::fs::write(
        root.join("guide/borrowing.md"),
        "# Borrowing rules\n\nThe borrow checker rejects two mutable references at once.\n",
    )
    .unwrap();
    std::fs::write(
        root.join("guide/ownership.md"),
        "# Ownership\n\nA value has one owner; the borrow checker is described in the guide.\n",
    )
    .unwrap();
    std::fs::write(
        root.join("arabic.md"),
        "# دليل البحث\n\nهذا مستشفى كبير، والبَحْث يعمل بدون تشكيل.\n",
    )
    .unwrap();
    std::fs::write(
        root.join("page.html"),
        "<html><head><title>Config &amp; flags</title><script>var x=1;</script></head>\
         <body><h1>Config</h1><p>The portwarden tool reads <b>procfs</b>.</p></body></html>",
    )
    .unwrap();
    std::fs::write(
        root.join("notes.txt"),
        "Plain text about the serde derive macro.\n",
    )
    .unwrap();
    root
}

fn built() -> (rusqlite::Connection, PathBuf) {
    let root = corpus("corpus");
    let db = root.join("index.db");
    let mut conn = index::open(&db).unwrap();
    index::build(&mut conn, &root).unwrap();
    (conn, root)
}

#[test]
fn every_readable_file_is_indexed() {
    let (conn, root) = built();
    assert_eq!(index::count(&conn).unwrap(), 5);
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_title_match_outranks_a_body_match() {
    let (conn, root) = built();
    let hits = index::search(&conn, "borrowing rules", 10).unwrap();
    assert!(!hits.is_empty());
    assert!(
        hits[0].path.ends_with("borrowing.md"),
        "first hit was {}",
        hits[0].path
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_bare_term_finds_documents_that_mention_it() {
    let (conn, root) = built();
    let hits = index::search(&conn, "borrow", 10).unwrap();
    assert_eq!(hits.len(), 2, "hits: {hits:?}");
    assert!(hits.iter().all(|hit| !hit.fuzzy));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn arabic_finds_text_written_with_diacritics() {
    let (conn, root) = built();
    let hits = index::search(&conn, "البحث", 10).unwrap();
    assert_eq!(hits.len(), 1, "hits: {hits:?}");
    assert!(hits[0].path.ends_with("arabic.md"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn alef_forms_are_interchangeable() {
    let (conn, root) = built();
    // The document says مستشفى; the query uses the yeh form and no diacritics.
    let hits = index::search(&conn, "مستشفي", 10).unwrap();
    assert_eq!(hits.len(), 1, "hits: {hits:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn a_typo_falls_back_to_fuzzy() {
    let (conn, root) = built();
    let hits = index::search(&conn, "borow", 10).unwrap();
    assert!(!hits.is_empty(), "no fuzzy hit for a one-letter typo");
    assert!(hits[0].fuzzy);
    assert!(
        hits[0].path.ends_with("borrowing.md"),
        "first: {}",
        hits[0].path
    );
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn fuzzy_does_not_answer_with_noise() {
    let (conn, root) = built();
    let hits = index::search(&conn, "zzzqqq", 10).unwrap();
    assert!(hits.is_empty(), "noise: {hits:?}");
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn html_loses_tags_scripts_and_entities() {
    let (conn, root) = built();
    let title: String = conn
        .query_row(
            "SELECT title FROM docs WHERE path LIKE '%page.html'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(title, "Config & flags");
    let body: String = conn
        .query_row(
            "SELECT body FROM docs WHERE path LIKE '%page.html'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!body.contains('<'), "tags left in body: {body}");
    assert!(!body.contains("var x"), "script left in body: {body}");
    assert!(body.contains("procfs"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn the_served_page_escapes_the_query_and_links_the_hits() {
    let (_conn, root) = built();
    let db = root.join("index.db");
    let page = server::render(&db, "/?q=%3Cscript%3E").unwrap();
    assert!(!page.contains("<script>"), "query not escaped");
    assert!(page.contains("&lt;script&gt;"));
    let page = server::render(&db, "/?q=procfs").unwrap();
    assert!(page.contains("<mark>"), "no highlight in {page}");
    assert!(page.contains("page.html"));
    let _ = std::fs::remove_dir_all(root);
}

#[test]
fn an_empty_index_searches_without_panicking() {
    let dir = scratch("empty");
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("empty.db");
    let mut conn = index::open(&db).unwrap();
    let stats = index::build(&mut conn, Path::new(&dir)).unwrap();
    assert_eq!(stats.files_indexed, 0);
    assert!(index::search(&conn, "anything", 5).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
