#!/bin/sh
set -eu

here=$(cd "$(dirname "$0")" && pwd)
root=$(cd "$here/../.." && pwd)
php_app=$1
crate_dir=$2
rust_app=$3
rounds=${4:-2}
port=${5:-18731}
work=$(mktemp -d)
lararust="$root/target/release/lararust"
php=${LARARUST_PHP:-php}

"$lararust" ext-shadow-install --php-app "$php_app" --extension Plesk
cp "$crate_dir/.gate/seed.sqlite" "$work/production.sqlite"

python3 "$here/fake_plesk.py" "$port" &
server=$!
trap 'kill "$server" 2>/dev/null || true' EXIT
until python3 -c "import socket; socket.create_connection(('127.0.0.1', $port), 1)" 2>/dev/null; do
    sleep 0.2
done

export APP_ENV=local APP_DEBUG=false DB_CONNECTION=sqlite DB_DATABASE="$work/production.sqlite" DB_URL=
export CACHE_STORE=array SESSION_DRIVER=array QUEUE_CONNECTION=sync MAIL_MAILER=array BROADCAST_CONNECTION=null LOG_CHANNEL=stderr
round=1
while [ "$round" -le "$rounds" ]; do
    (cd "$php_app" && "$php" "$here/drive.php" "$php_app" "$port" "$round")
    round=$((round + 1))
done
unset DB_CONNECTION DB_DATABASE DB_URL

cd "$root"
"$lararust" ext-shadow "$crate_dir" --php-app "$php_app" --rust-app "$rust_app" --promote-after "$((rounds * 7))"
