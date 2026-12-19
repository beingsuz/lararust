#!/bin/sh
set -e
dir=$(mktemp -d)
printf 'hello from the browser\n' > "$dir/notes.txt"
echo iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg== | base64 -d > "$dir/pixel.png"
head -c 10600000 /dev/zero | tr '\0' 'z' > "$dir/big.log"
cd "$(dirname "$0")"
NODE_PATH=/usr/lib/node_modules node upload.js "$LW_PHP" "$dir" > "$dir/php.json"
NODE_PATH=/usr/lib/node_modules node upload.js "$LW_RUST" "$dir" > "$dir/rust.json"
cmp "$dir/php.json" "$dir/rust.json" && echo "browser steps identical"
q="select a.filename, a.mime_type, a.filesize, m.message from ticket_message_attachments a join ticket_messages m on m.id = a.ticket_message_id order by a.id"
[ "$(sqlite3 "$LW_PHP_DB" "$q")" = "$(sqlite3 "$LW_RUST_DB" "$q")" ] && echo "attachment rows identical"
for f in $(sqlite3 "$LW_PHP_DB" "select path from ticket_message_attachments order by id"); do sha1sum "$LW_PHP_STORAGE/$f" | cut -d' ' -f1; done > "$dir/php.sha"
for f in $(sqlite3 "$LW_RUST_DB" "select path from ticket_message_attachments order by id"); do sha1sum "$LW_RUST_STORAGE/$f" | cut -d' ' -f1; done > "$dir/rust.sha"
cmp "$dir/php.sha" "$dir/rust.sha" && echo "stored files identical"
