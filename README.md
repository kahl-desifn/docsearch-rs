# docsearch-rs

Offline search over a Markdown and HTML docs tree: one binary, one SQLite file, a search box on
loopback. No server to run, no account, no network.

```
$ docsearch-rs index ~/docs --db docs.db
indexed 668 of 670 file(s), 2 skipped, 9.0 MiB of text -> docs.db

$ docsearch-rs search "ratatui backend" --db docs.db --limit 2
1. Ratatui
   /home/you/docs/ratatui/README.md
    … https://«ratatui».rs/tutorials/hello-world/
«Backends»]: https://«ratatui».rs/concepts/«backends»/

2. Breaking Changes
   /home/you/docs/ratatui/BREAKING-CHANGES.md
    … https://github.com/«ratatui»/«ratatui»/pull/1254
```

`«»` marks the matched words. `docsearch-rs serve` puts the same search behind a page on
`http://127.0.0.1:8080/`.

## Why

`grep -r` finds the word; it does not tell you which document is about it, and it does not handle Arabic
where the same word is written with or without diacritics, with an alef or a hamza. docsearch-rs builds
an FTS5 index with a folded copy of every document next to the original text, so `مستشفي` finds
`مُسْتَشْفَى`, and a misspelling still finds the page.

## Quick start

```sh
# index a tree of .md, .markdown, .mdx, .html and .txt files
docsearch-rs index ~/notes --db notes.db

# search it
docsearch-rs search "borrow checker" --db notes.db

# the same, as JSON, for a script
docsearch-rs search "borrow checker" --db notes.db --json

# a search box in the browser
docsearch-rs serve --db notes.db --port 8080
```

## Commands

| Command | Flags | What it does |
| --- | --- | --- |
| `docsearch-rs index <DIR>` | `--db PATH`, `--json` | Walk the tree and rebuild the index |
| `docsearch-rs search <QUERY>` | `--db`, `--limit N`, `--json` | Ranked hits with a highlighted snippet |
| `docsearch-rs serve` | `--db`, `--port N` | Search box on `127.0.0.1`, one request at a time |
| `docsearch-rs stats` | `--db`, `--json` | How many documents the index holds |

Exit codes: `0` success, `2` an error. A query with no hits prints `no match` and exits `0`.

## How a query is answered

```mermaid
flowchart LR
    F[.md / .html / .txt] -->|title + text| X[extract]
    X -->|fold: strip diacritics, unify alef| N[norm column]
    X -->|original words| B[body column]
    B --> S[(SQLite FTS5)]
    N --> S
    Q[query] -->|quote each term, prefix match| S
    S -->|bm25| R[ranked hits]
    R -->|no hits| Z[fuzzy: title subsequence + term coverage]
    Z --> R
```

- Every term is quoted and prefix-matched, so a partial word works and no query can inject FTS5 syntax.
- Ranking is `bm25` from SQLite; a title match naturally scores above a passing mention in a body.
- The fuzzy fallback only answers when a title is close to the query or when every term appears in the
  body. A query nothing resembles returns nothing rather than a page of noise; that was a real bug
  caught on a 670-file corpus, where `borrow checker` returned unrelated READMEs.
- HTML loses `<script>`, `<style>`, tags and the common entities; Markdown loses heading markers, list
  bullets, emphasis and link targets, keeping the visible words. Fenced code is kept.

## Benchmarks

Measured on 1 vCPU / 1.9 GiB / Linux 7.3.4, indexing the 670 Markdown files (9.0 MiB of text) of a local
Cargo registry checkout. Raw output: `docs/evidence/real-corpus.txt`.

| Step | Result |
| --- | --- |
| `index` (668 files, 9.0 MiB) | 0.47 s wall, 48 MiB peak RSS |
| `search` on the 668-document index | 5-15 ms wall, spawn included |
| Index size | about 21 MiB for 9.0 MiB of text (FTS5 stores the folded copy too) |

The indexer is single-threaded on purpose: one pass, one transaction, and the whole thing is under a
second for a corpus this size. It reads files with `read_to_string`, so a binary file with a `.md`
extension is counted as skipped rather than indexed.

## Accuracy

- **The index is the file system, not a crawl.** Nothing is fetched; it holds exactly what the walk
  found, and `index` prints how many files it read and how many it skipped.
- **Arabic folding is a fixed table**, not a stemmer: diacritics (U+0610-U+065F, U+0670, U+06D6-U+06ED),
  tatweel, `أإآٱ` to `ا`, `ى` to `ي`, `ة` to `ه`, Persian `ی`/`ک` to their Arabic forms, and Latin
  lowercasing. It is tested in both directions.
- **Prefix matching means a shorter query can over-match** (`rust` also matches `rusty`). The snippet
  shows why a document was returned.
- **No stemming and no synonyms.** `running` does not find `run`.

## Known limitations

- **FTS5 only, no vector search.** Semantically similar wording is not found.
- **One index per database, rebuilt whole.** `index` clears and refills; there is no incremental update
  and no file watching.
- **The server is loopback-only and single-threaded**, with no auth, no TLS and no pagination. It is a
  local search box, not a service.
- **Hits link to `file://` paths.** A browser may refuse to open them; the path is printed either way.
- **Binary and non-UTF-8 files are skipped**, and counted as skipped.
- **`--limit` is the only ranking control.** No field weights, no date filter.
- **UNVERIFIED:** the Windows build compiles in CI and has never been run on Windows by this project.

## Roadmap

- Incremental reindex by modification time.
- Field weights (title above headings above body) exposed as flags.
- A `--watch` mode that updates the index as files change.
- Page through results in the web UI.

## Development

```
cargo test --all
cargo clippy --all-targets --all-features -- -D warnings
```

`docs/VERIFICATION.md` records what was run and what was not. MIT licensed.
