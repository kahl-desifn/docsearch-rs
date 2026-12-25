//! A loopback HTTP search box. One request at a time, no framework.

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::index;

/// Serve the search page until the process is stopped.
///
/// # Errors
///
/// Returns an error when the port cannot be bound.
pub fn serve(db: PathBuf, port: u16) -> Result<()> {
    let listener = TcpListener::bind(("127.0.0.1", port))
        .with_context(|| format!("binding 127.0.0.1:{port}"))?;
    eprintln!(
        "docsearch-rs listening on http://127.0.0.1:{port}/  (index: {})",
        db.display()
    );
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let mut reader = BufReader::new(stream.try_clone()?);
        let mut request_line = String::new();
        if reader.read_line(&mut request_line).is_err() {
            continue;
        }
        let target = request_line
            .split_whitespace()
            .nth(1)
            .unwrap_or("/")
            .to_string();
        let body = match render(&db, &target) {
            Ok(body) => body,
            Err(err) => format!("<h1>error</h1><pre>{}</pre>", escape(&err.to_string())),
        };
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            body.len(),
            body
        );
        let _ = stream.write_all(response.as_bytes());
        let _ = stream.flush();
    }
    Ok(())
}

/// Render one page for a request target such as `/?q=rust`.
pub fn render(db: &Path, target: &str) -> Result<String> {
    let query = target
        .split_once('?')
        .map(|(_, rest)| rest)
        .unwrap_or_default()
        .split('&')
        .find_map(|pair| pair.strip_prefix("q="))
        .map(decode)
        .unwrap_or_default();
    let mut page = String::from(
        "<!doctype html><meta charset=\"utf-8\"><title>docsearch-rs</title>\
         <style>body{font-family:system-ui,sans-serif;max-width:46rem;margin:3rem auto;padding:0 1rem;\
         color:#111}input{width:100%;padding:.6rem;font-size:1.1rem}li{margin:1rem 0}\
         a{color:#0645ad;text-decoration:none}.s{color:#444;font-size:.92rem}.f{color:#b45309;font-size:.8rem}\
         code{background:#f3f4f6;padding:0 .2rem}</style>\
         <h1>docsearch-rs</h1>",
    );
    page.push_str(&format!(
        "<form><input name=\"q\" value=\"{}\" placeholder=\"search the docs\" autofocus></form>",
        escape(&query)
    ));
    if !query.trim().is_empty() {
        let conn = index::open(db)?;
        let hits = index::search(&conn, &query, 20)?;
        page.push_str(&format!("<p class=\"s\">{} result(s)</p><ol>", hits.len()));
        for hit in hits {
            page.push_str(&format!(
                "<li><a href=\"file://{}\">{}</a> <span class=\"s\">· {}</span>{}{}</li>",
                escape(&hit.path),
                escape(&hit.title),
                escape(&hit.path),
                if hit.fuzzy {
                    " <span class=\"f\">fuzzy</span>"
                } else {
                    ""
                },
                format_args!("<div class=\"s\">{}</div>", highlight(&hit.snippet)),
            ));
        }
        page.push_str("</ol>");
    }
    Ok(page)
}

fn decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                } else {
                    out.push(b'%');
                    i += 1;
                }
            }
            byte => {
                out.push(byte);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// `«` and `»` are the FTS snippet markers, turned into `<mark>`.
fn highlight(snippet: &str) -> String {
    escape(snippet)
        .replace('«', "<mark>")
        .replace('»', "</mark>")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_and_plus_are_decoded() {
        assert_eq!(decode("rust+pdf"), "rust pdf");
        assert_eq!(decode("%D9%85%D8%B3%D8%AA%D8%B4%D9%81%D9%89"), "مستشفى");
    }
}
