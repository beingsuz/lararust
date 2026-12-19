#!/bin/sh
flow="$1"; php="$2"; rust="$3"; php_db="$4"; rust_db="$5"; query="$6"
here="$(cd "$(dirname "$0")" && pwd)"
out="$(mktemp -d)"
trap 'rm -rf "$out"' EXIT
NODE_PATH=/usr/lib/node_modules node "$here/$flow" "$php" "$php_db" > "$out/php.json"
NODE_PATH=/usr/lib/node_modules node "$here/$flow" "$rust" "$rust_db" > "$out/rust.json"
python3 - "$out" <<'PY'
import json, sys
php = json.load(open(sys.argv[1] + '/php.json')); rust = json.load(open(sys.argv[1] + '/rust.json'))
diffs = 0
for a, b in zip(php, rust):
    same = a == b
    diffs += 0 if same else 1
    print(('SAME ' if same else 'DIFF ') + a['step'])
    if not same:
        for k in sorted(set(a) | set(b)):
            if a.get(k) != b.get(k):
                print('   ', k, '\n      php :', json.dumps(a.get(k))[:700], '\n      rust:', json.dumps(b.get(k))[:700])
only = [a['step'] for a, b in zip(php, rust) if a != b and {k for k in set(a) | set(b) if a.get(k) != b.get(k)} == {'nav'}]
print('steps', len(php), 'differences', diffs, 'of which only in the navigation bar', len(only))
PY
if [ -n "$query" ]; then
  sqlite3 "$php_db" "$query" > "$out/php-db.txt"
  sqlite3 "$rust_db" "$query" > "$out/rust-db.txt"
  if cmp -s "$out/php-db.txt" "$out/rust-db.txt"; then echo "database rows: SAME"; else echo "database rows: DIFF"; diff "$out/php-db.txt" "$out/rust-db.txt" | head -20; fi
fi
