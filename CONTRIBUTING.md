# Contributing

Bug reports and focused pull requests are welcome.

## Before you send a change

```
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all
./scripts/e2e.sh
```

All four have to pass. `scripts/e2e.sh` builds a throwaway docs tree and runs the binary against it,
including the HTTP page through `curl`; it needs `bash` and `curl`.

## Ground rules

- **Claims need a run behind them.** If you change extraction, ranking or the page, add a check to
  `scripts/e2e.sh` or `tests/index.rs` and paste the output in the pull request. Nothing in the README
  should describe behaviour nobody executed.
- **The fuzzy fallback must stay quiet.** A query that resembles nothing returns nothing. Widening it
  until it always answers is the bug this project already fixed once.
- **Arabic folding is a fixed table** in `src/normalize.rs`, not a stemmer. Add a case to its tests when
  you add a mapping, in both directions.
- **No new runtime dependency without a reason** in the pull request. SQLite comes from `rusqlite` with
  the bundled feature so the binary stays self-contained.

## Style

`rustfmt` and `clippy` decide formatting and lints. Comments explain why. Doc comments on public items.

## Reporting a bug

Include the command, the index size (`docsearch-rs stats --db ...`), and whether the file that was
missed is UTF-8. A skipped file is counted as skipped by `index`, so that number is the first thing to
check.

MIT licensed contributions; by sending a pull request you agree to license it under the same terms.
