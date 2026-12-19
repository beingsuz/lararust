#!/bin/sh
set -e
H=$(~/Documents/GitHub/lararust/tools/php/php -r 'echo password_hash("secret123", PASSWORD_BCRYPT, ["cost"=>10]);')
for db in "$@"; do
    sqlite3 "$db" "update users set password='$H' where id in (2,3); update settings set value='1' where key='mail_must_verify';"
done
