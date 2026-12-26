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

Measured on 1 vCPU / 1.9 GiB / Linux 7.3.4, indexing the Markdown files of a local Cargo registry
checkout (670 files, 9.0 MiB of extracted text). Wall clock around the whole process, spawn included;
searches are 20 runs with the median reported. Raw output: `docs/bench.txt`.

| Step | Result |
| --- | --- |
| `index` (668 files, 9.0 MiB) | 359 ms wall, 53 MiB peak RSS |
| `search "serde derive"` (FTS5 path) | 3.1 ms |
| `search "ratatui backend"` (FTS5 path) | 4.2 ms |
| `search "borrow checker"` (fuzzy path, no FTS hits) | 12.4 ms |
| `search "مستشفى"` (fuzzy path) | 9.6 ms |
| Index file | 41 MiB, about 4.6x the text, because the folded copy is stored too |

The fuzzy path was 56.7 ms before hardening and 12.4 ms after (58.3 to 9.6 ms for the Arabic query):
the folded text is now written at index time instead of being recomputed for every document on every
query, and a query only reads the bodies of documents that mention one of its terms. The index is
bigger for it, which is the trade recorded above.

The indexer is single-threaded on purpose: one pass, one transaction. It reads files with
`read_to_string`, so a binary file with a `.md` extension is counted as skipped rather than indexed.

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
- **The index is roughly 4.6x the text it holds**, because the folded copy is stored next to the
  original. That is the price of the 12 ms fuzzy path.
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
./scripts/e2e.sh
```

`scripts/e2e.sh` builds a small docs tree in a temp directory (Markdown, HTML with a script tag, an
Arabic document, a path with spaces, a CRLF file, a non-UTF8 file), indexes it, and runs 21 checks
against the binary, including the HTTP page with `curl`.

`docs/VERIFICATION.md` records what was run and what was not. MIT licensed.
