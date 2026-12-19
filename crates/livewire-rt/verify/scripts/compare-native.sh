#!/bin/sh
flow="$1"; php="$2"; rust="$3"; php_db="$4"; rust_db="$5"; query="$6"
here="$(cd "$(dirname "$0")" && pwd)"
NODE_PATH=/usr/lib/node_modules node "$here/$flow" "$php" > /tmp/lw-native-php.json
NODE_PATH=/usr/lib/node_modules node "$here/$flow" "$rust" > /tmp/lw-native-rust.json
python3 - "$php" "$rust" <<'PY'
import json, sys
php = json.load(open('/tmp/lw-native-php.json')); rust = json.load(open('/tmp/lw-native-rust.json'))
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
  sqlite3 "$php_db" "$query" > /tmp/lw-native-php-db.txt
  sqlite3 "$rust_db" "$query" > /tmp/lw-native-rust-db.txt
  if cmp -s /tmp/lw-native-php-db.txt /tmp/lw-native-rust-db.txt; then echo "database rows: SAME"; else echo "database rows: DIFF"; diff /tmp/lw-native-php-db.txt /tmp/lw-native-rust-db.txt | head -20; fi
fi
