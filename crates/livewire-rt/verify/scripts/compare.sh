#!/bin/sh
set -e
[ -f /tmp/lw-rust.pid ] && kill "$(cat /tmp/lw-rust.pid)" 2>/dev/null || true
sleep 1
rm -f /tmp/lw-rust.sqlite-wal /tmp/lw-rust.sqlite-shm
cp /tmp/lw-php.base.sqlite /tmp/lw-php.sqlite
cp /tmp/lw-rust.base.sqlite /tmp/lw-rust.sqlite
H=$(~/Documents/GitHub/lararust/tools/php/php -r 'echo password_hash("resettoken123", PASSWORD_BCRYPT, ["cost"=>10]);')
NOW=$(date -u '+%Y-%m-%d %H:%M:%S')
for db in /tmp/lw-php.sqlite /tmp/lw-rust.sqlite; do sqlite3 $db "delete from password_reset_tokens; insert into password_reset_tokens values ('alice@example.test','$H','$NOW');"; done
/tmp/lwdiff/restart-rust.sh
cd /tmp/lwbrowser
NODE_PATH=/usr/lib/node_modules node flow.js http://127.0.0.1:8211 > php.json
NODE_PATH=/usr/lib/node_modules node flow.js http://127.0.0.1:8212 > rust.json
q="select first_name,last_name,email,email_verified_at is null, password like '\$2y\$%' from users where id=2; select count(*) from password_reset_tokens; select count(*), group_concat(distinct user_agent is not null), group_concat(distinct ip_address), sum(expires_at is null) from user_sessions where user_id=2;"
sqlite3 /tmp/lw-php.sqlite "$q" > php-db.txt
sqlite3 /tmp/lw-rust.sqlite "$q" > rust-db.txt
python3 - <<'PY'
import json
php=json.load(open('php.json')); rust=json.load(open('rust.json'))
diffs=0
for a,b in zip(php,rust):
    same = a==b
    diffs += 0 if same else 1
    print(('SAME ' if same else 'DIFF ')+a['step'])
    if not same:
        for k in set(a)|set(b):
            if a.get(k)!=b.get(k): print('   ',k,'\n      php :',json.dumps(a.get(k))[:600],'\n      rust:',json.dumps(b.get(k))[:600])
print('steps',len(php),'differences',diffs)
PY
echo "php db:"; cat php-db.txt; echo "rust db:"; cat rust-db.txt
