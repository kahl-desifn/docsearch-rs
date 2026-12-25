//! Turn a Markdown, HTML or text file into a title and searchable text.

/// What a file contributes to the index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extracted {
    pub title: String,
    pub body: String,
}

/// The kinds of file the indexer reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Markdown,
    Html,
    Text,
}

impl Kind {
    /// Guess the kind from the file name; `None` for anything not indexed.
    #[must_use]
    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
            "md" | "markdown" | "mdx" => Some(Self::Markdown),
            "html" | "htm" => Some(Self::Html),
            "txt" | "text" => Some(Self::Text),
            _ => None,
        }
    }
}

/// Extract the title and body of one file.
#[must_use]
pub fn extract(kind: Kind, raw: &str, fallback_title: &str) -> Extracted {
    match kind {
        Kind::Markdown => {
            let title = first_heading(raw)
                .map(|heading| strip_inline(&heading))
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| fallback_title.to_string());
            Extracted {
                title,
                body: strip_markdown(raw),
            }
        }
        Kind::Html => {
            let title = html_title(raw).unwrap_or_else(|| fallback_title.to_string());
            Extracted {
                title,
                body: strip_html(raw),
            }
        }
        Kind::Text => Extracted {
            title: fallback_title.to_string(),
            body: raw.trim().to_string(),
        },
    }
}

fn first_heading(raw: &str) -> Option<String> {
    raw.lines()
        .find_map(|line| line.strip_prefix("# ").map(|rest| rest.trim().to_string()))
        .filter(|title| !title.is_empty())
}

fn html_title(raw: &str) -> Option<String> {
    let lowered = raw.to_ascii_lowercase();
    let start = lowered.find("<title")?;
    let open_end = lowered[start..].find('>')? + start + 1;
    let close = lowered[open_end..].find("</title>")? + open_end;
    let title = decode_entities(&raw[open_end..close]).trim().to_string();
    (!title.is_empty()).then_some(title)
}

/// Markdown to plain text: fenced code is kept, its fence markers dropped;
/// link and image syntax collapses to the visible words.
fn strip_markdown(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut in_fence = false;
    for line in raw.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence {
            out.push_str(line);
            out.push('\n');
            continue;
        }
        let mut text = line.trim_start_matches('#').trim_start().to_string();
        if let Some(rest) = text.strip_prefix('>') {
            text = rest.trim_start().to_string();
        }
        for marker in ["- ", "* ", "+ "] {
            if let Some(rest) = text.strip_prefix(marker) {
                text = rest.to_string();
                break;
            }
        }
        out.push_str(&strip_inline(&text));
        out.push('\n');
    }
    out.trim().to_string()
}

fn strip_inline(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        match c {
            '[' => {
                // `[label](target)` and `![alt](src)` both keep the label.
                if let Some(close) = find_char(&bytes, i + 1, ']') {
                    if bytes.get(close + 1) == Some(&'(') {
                        if let Some(end) = find_char(&bytes, close + 2, ')') {
                            let label: String = bytes[i + 1..close].iter().collect();
                            out.push_str(&strip_inline(&label));
                            i = end + 1;
                            continue;
                        }
                    }
                }
                i += 1;
            }
            '`' | '*' | '_' => i += 1,
            '!' if bytes.get(i + 1) == Some(&'[') => i += 1,
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn find_char(chars: &[char], from: usize, needle: char) -> Option<usize> {
    (from..chars.len()).find(|&i| chars[i] == needle)
}

fn strip_html(raw: &str) -> String {
    let lowered = raw.to_ascii_lowercase();
    let mut text = String::with_capacity(raw.len());
    let mut i = 0;
    while i < lowered.len() {
        if lowered[i..].starts_with("<script") || lowered[i..].starts_with("<style") {
            let tag = if lowered[i..].starts_with("<script") {
                "</script>"
            } else {
                "</style>"
            };
            i = lowered[i..]
                .find(tag)
                .map_or(lowered.len(), |p| i + p + tag.len());
            continue;
        }
        if let Some(c) = lowered[i..].chars().next() {
            if c == '<' {
                i += lowered[i..].find('>').map_or(1, |p| p + 1);
                text.push(' ');
                continue;
            }
            text.push(c);
            i += c.len_utf8();
        } else {
            break;
        }
    }
    decode_entities(&text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn decode_entities(text: &str) -> String {
    text.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}
