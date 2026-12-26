#!/usr/bin/env bash
# End-to-end: build a real docs tree, index it, search it, serve it.
set -u
BIN=${BIN:-./target/release/docsearch-rs}
WORK=$(mktemp -d)
PASS=0; FAIL=0; N=0
check() { N=$((N+1)); if eval "$2" >/dev/null 2>&1; then PASS=$((PASS+1)); printf 'ok %2d  %s\n' "$N" "$1"; else FAIL=$((FAIL+1)); printf 'FAIL %2d  %s\n' "$N" "$1"; fi }
cleanup() { [ -n "${SRV:-}" ] && kill "$SRV" 2>/dev/null; rm -rf "$WORK"; }
trap cleanup EXIT

mkdir -p "$WORK/docs/guide" "$WORK/docs/api" "$WORK/docs/with space"
cat > "$WORK/docs/guide/borrowing.md" <<'MD'
# Borrowing rules

The borrow checker rejects two mutable references at once.
MD
cat > "$WORK/docs/guide/ownership.md" <<'MD'
# Ownership

A value has one owner. The borrow checker is explained in the guide.
MD
cat > "$WORK/docs/api/config.html" <<'HTML'
<html><head><title>Config &amp; flags</title><script>var leak = "secret";</script></head>
<body><h1>Config</h1><p>The portwarden tool reads <b>procfs</b>.</p></body></html>
HTML
cat > "$WORK/docs/api/arabic.md" <<'MD'
# دليل البحث

هذا مُسْتَشْفَى كبير، والبَحْث يعمل بدون تشكيل.
MD
printf 'plain text about the serde derive macro\r\nsecond line\r\n' > "$WORK/docs/with space/crlf notes.txt"
printf 'binary\0\0not utf8\xff\xfe' > "$WORK/docs/blob.md"

DB="$WORK/index.db"
check "index builds"                     "\$BIN index \"\$WORK/docs\" --db \"\$DB\""
check "index reports 6 files seen"       "\$BIN index \"\$WORK/docs\" --db \"\$DB\" --json | grep -q '\"files_seen\": 6'"
check "the binary file is skipped"       "\$BIN index \"\$WORK/docs\" --db \"\$DB\" --json | grep -q '\"skipped\": 1'"
check "stats counts 5 documents"         "\$BIN stats --db \"\$DB\" --json | grep -q '\"documents\":5'"
check "rebuilding does not duplicate"    "\$BIN index \"\$WORK/docs\" --db \"\$DB\" >/dev/null && \$BIN stats --db \"\$DB\" --json | grep -q '\"documents\":5'"
check "a body term finds both documents" "[ \$(\$BIN search borrow --db \"\$DB\" --json | grep -c '\"path\"') -eq 2 ]"
check "the title match comes first"      "\$BIN search 'borrowing rules' --db \"\$DB\" --limit 1 | head -1 | grep -qi borrowing"
check "a typo still finds the page"      "\$BIN search borow --db \"\$DB\" | grep -q '\[fuzzy\]'"
check "noise returns nothing"            "\$BIN search zzzqqq --db \"\$DB\" | grep -q 'no match'"
check "arabic without diacritics works"  "\$BIN search 'مستشفي' --db \"\$DB\" --json | grep -q arabic.md"
check "an alef variant still matches"    "\$BIN search 'دليل' --db \"\$DB\" --json | grep -q arabic.md"
check "html loses its script"            "\$BIN search 'leak' --db \"\$DB\" | grep -q 'no match'"
check "html keeps its text"              "\$BIN search procfs --db \"\$DB\" --json | grep -q config.html"
check "a path with spaces indexes"       "\$BIN search 'serde derive' --db \"\$DB\" --json | grep -q 'with space'"
check "CRLF text is searchable"          "\$BIN search 'second line' --db \"\$DB\" --json | grep -q 'crlf notes.txt'"
check "an empty query returns nothing"   "\$BIN search '' --db \"\$DB\" | grep -q 'no match'"
check "limit is respected"               "[ \$(\$BIN search borrow --db \"\$DB\" --limit 1 --json | grep -c '\"path\"') -eq 1 ]"
check "a new index path starts empty"    "\$BIN stats --db \"\$WORK/fresh.db\" --json | grep -q '\"documents\":0'"

PORT=8899
"$BIN" serve --db "$DB" --port $PORT >/dev/null 2>&1 & SRV=$!
sleep 1
check "the page answers over http"       "curl -s 'http://127.0.0.1:$PORT/?q=procfs' | grep -q '<mark>'"
check "the page escapes a script query"  "! curl -s 'http://127.0.0.1:$PORT/?q=%3Cscript%3E' | grep -q '<script>alert'"
check "the page shows a hit count"       "curl -s 'http://127.0.0.1:$PORT/?q=borrow' | grep -q 'result(s)'"
kill $SRV 2>/dev/null; SRV=""

echo
echo "e2e: $PASS checks, $FAIL failures"
[ "$FAIL" -eq 0 ]
