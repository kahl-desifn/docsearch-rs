# Verification log

Every claim in the README comes from a command run in this environment. Raw output is in
`docs/evidence/`.

## What was verified

| Claim | How | Evidence |
| --- | --- | --- |
| A real docs tree indexes | 670 Markdown files (9.0 MiB) from a Cargo registry checkout, 668 indexed, 2 skipped | `docs/evidence/real-corpus.txt` |
| Indexing is fast enough to be interactive | 0.47 s wall, 48 MiB peak RSS for that tree | `docs/evidence/real-corpus.txt` |
| Search returns the expected document first | `ratatui backend` puts the ratatui README first, then its changelog | `docs/evidence/real-corpus.txt` |
| Arabic is found without diacritics | `مستشفي` finds a document that says `مُسْتَشْفَى`; the alef forms fold together | `tests/index.rs` |
| A title match outranks a body mention | `borrowing rules` returns the document titled with it first | `tests/index.rs` |
| A typo still finds the page | `borow` returns the borrowing document, marked fuzzy | `tests/index.rs` |
| Fuzzy does not answer with noise | `zzzqqq` returns nothing; `borrow checker` on the real corpus returns nothing rather than unrelated READMEs | `tests/index.rs`, `docs/evidence/real-corpus.txt` |
| HTML extraction drops tags, scripts and entities | title `Config & flags`, no `<`, no `var x`, `procfs` kept | `tests/index.rs` |
| The web page escapes the query and highlights hits | `/?q=<script>` is escaped, `/?q=procfs` contains `<mark>` | `tests/index.rs` |
| An empty index does not panic | build over an empty directory, then search | `tests/index.rs` |
| The served page answers a real HTTP request | `curl 'http://127.0.0.1:8791/?q=ratatui+backend'` returned 4 hits with `<mark>` around the matched words, and a `<script>` query was escaped | `docs/evidence/web-ui.txt` |
| The whole pipeline works end to end from one script | `scripts/e2e.sh`: 21 checks over a temp docs tree, including a script tag in HTML, a path with spaces, a CRLF file, a non-UTF8 file and the HTTP page | `docs/evidence/e2e.txt` |
| The published Linux binary runs | downloaded `docsearch-rs-x86_64-unknown-linux-musl.tar.gz` from the v0.1.0 release and ran `--version`, `index`, `search` (Latin, Arabic, typo), `stats` and `serve` + `curl` on it; `file` says `static-pie linked` | `docs/evidence/release.txt` |
| The fuzzy path is fast enough to feel instant | 56.7 ms before hardening, 12.4 ms after, on 668 documents | `docs/bench.txt` |
| A closed pipe is not a crash | `search ... \| head -4` exits cleanly | run by hand while writing the README; the `out()` helper returns `Ok` on `BrokenPipe` |

## Not verified

- **The web UI in a browser.** The page is fetched over HTTP and asserted as text; nobody clicked a hit,
  and a `file://` link may be blocked by the browser.
- **`serve` under concurrent requests.** It handles one connection at a time by design; nothing tested
  two clients at once.
- **Windows.** The zip builds in CI and was never executed on Windows. macOS is not built at all
  (the runners are cancelled in the queue for this account).
- **Linux other than this box.** The artifact ran on one Linux 7.3.4 x86_64 machine. The README's Windows line is about the
  release matrix of the other projects in this series, not a claim about this one.
- **A corpus much larger than 9 MiB.** The single-transaction build was not measured past that.
- **An index written by an older version.** `open` drops the tables when the layout changed rather than
  migrating, so an old index is rebuilt, not upgraded. Nothing tested a downgrade.

## Research Protocol notes

- **The fuzzy fallback shipped noise first.** On the real corpus, `borrow checker` returned a vcpkg
  README, a changelog and a BIP39 word list, because a loose subsequence match on a long title always
  scores above zero. The rule now requires a close title match or every query term present in the body,
  and a query nothing resembles returns nothing. A test pins it (`fuzzy_does_not_answer_with_noise`).
- **`| head` crashed the binary.** Printing with `println!` panicked on `EPIPE`. Output now goes through
  one helper that treats a closed pipe as the end of the work.
- **Markdown titles kept their badge markup.** The first `# ` heading was taken raw, so titles read
  `vcpkg-rs [![Windows](...)]`. The heading now goes through the same inline stripper as the body.
- **Snippet markers looked like Markdown links.** `[` and `]` around a match read as `[Serde]` in the
  terminal; the markers are now `«»`.

## Hardening notes (day 2)

- **The fuzzy path was doing 9 MiB of folding per query.** Every miss re-folded the full body of all
  668 documents, so `borrow checker` took 56.7 ms while an FTS hit took 4 ms. The folded title and body
  are now columns written at index time, and the scan is limited to documents a `LIKE` prefilter keeps.
  12.4 ms, at the cost of a 41 MiB index.
- **The first prefilter broke the typo case.** Filtering candidates on `norm_body LIKE '%term%'` meant
  `borow` matched nothing, which is exactly what fuzzy search is for. Titles are short, so they are all
  compared now, and only the body coverage step uses the prefilter. A test pins the typo case.
- **Three e2e checks failed on their own quoting.** `stats --json` prints compact JSON (`{"documents":5}`)
  while `index --json` pretty-prints with a space; the grep patterns assumed both were spaced. The
  checks were wrong, not the binary.

## Known limits at 0.1.0

- FTS5 only, no embeddings.
- Whole-tree rebuild; no incremental index and no file watching.
- Loopback-only, single-threaded server with no auth.
