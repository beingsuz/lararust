#!/bin/sh
set -e
here="$(cd "$(dirname "$0")" && pwd)"
verify="$(dirname "$here")"
repo="$(cd "$verify/../../.." && pwd)"
work="${LW_WORK:-/tmp/lw-verify}"
php_port="${LW_PHP_PORT:-8291}"
rust_port="${LW_RUST_PORT:-8292}"
backend_port="${LW_BACKEND_PORT:-8293}"
paymenter="${LW_PAYMENTER:-$HOME/Documents/GitHub/paymenter-src}"
scaffold="${LW_SCAFFOLD:-/tmp/interop-clean}"
php="${LARARUST_PHP:-$repo/tools/php/php}"
export LARARUST_PHP="$php" CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-6}"
mkdir -p "$work"

usage() {
    echo "usage: verify.sh [all|build|reset|serve|protocol|flows|shop|client|stack|stop]"
    echo "  LW_WORK=$work, ports LW_PHP_PORT=$php_port LW_RUST_PORT=$rust_port LW_BACKEND_PORT=$backend_port"
    echo "  LW_PAYMENTER=$paymenter LW_SCAFFOLD=$scaffold LW_KEEP=1 leaves the servers running"
}

stop_port() {
    for _ in $(seq 20); do
        pids=$(ss -ltnpH "sport = :$1" | grep -o 'pid=[0-9]*' | cut -d= -f2 | sort -u)
        [ -n "$pids" ] || return 0
        kill $pids 2>/dev/null || true
        sleep 1
    done
    echo "port $1 is still in use" >&2
    return 1
}

stop() {
    stop_port "$php_port"; stop_port "$rust_port"; stop_port "$backend_port"
}

php_copy() {
    rsync -a --delete --exclude .git --exclude 'storage/framework/sessions/*' --exclude 'storage/framework/cache/data/*' \
        --exclude 'storage/framework/views/*' --exclude 'storage/logs/*' --exclude 'storage/app/*' "$paymenter/" "$1/"
    cp -r "$verify/php/app/Livewire/Probe" "$1/app/Livewire/"
    cp -r "$verify/php/themes/default/views/probe" "$1/themes/default/views/"
    cat "$verify/php/routes.php" >> "$1/routes/web.php"
    sed -i "s#^DB_DATABASE=.*#DB_DATABASE=$2#; s#^CACHE_STORE=.*#CACHE_STORE=file#; s#^SESSION_DRIVER=.*#SESSION_DRIVER=file#" "$1/.env"
    grep -q "^MAIL_MAILER=" "$1/.env" || echo "MAIL_MAILER=log" >> "$1/.env"
    mkdir -p "$1/storage/framework/sessions" "$1/storage/framework/cache/data" "$1/storage/app"
}

build() {
    (cd "$repo" && cargo build --release --bin lararust -q)
    php_copy "$work/php" "$work/php.sqlite"
    php_copy "$work/backend" "$work/rust.sqlite"
    if [ ! -s "$work/base.sqlite" ]; then
        rm -f "$work/base.sqlite" && touch "$work/base.sqlite"
        (cd "$work/php" && DB_DATABASE="$work/base.sqlite" "$php" artisan migrate --force --seed >/dev/null)
        sqlite3 "$work/base.sqlite" < "$verify/db/base.sql"
    fi
    rm -rf "$work/rust" && cp -a "$scaffold" "$work/rust" && rm -rf "$work/rust/target"
    rm -f "$work/expect.txt"
    native_status=0
    "$repo/target/release/lararust" native "$paymenter" "$work/rust" --expect "$repo/tests/native/paymenter-expect.txt" > "$work/native.log" 2>&1 || native_status=$?
    grep -E "^(LOST|NEW) " "$work/native.log" > "$work/expect.txt" || true
    if [ "$native_status" -ne 0 ] && ! grep -q "^LOST " "$work/expect.txt"; then
        tail -5 "$work/native.log" >&2
        return 1
    fi
    sh "$here/overlay.sh" "$work/rust"
    mkdir -p "$work/rust/storage/framework/sessions"
    sed -i "s#^APP_NAME=.*#APP_NAME=Paymenter#; s#^APP_URL=.*#APP_URL=http://127.0.0.1:$rust_port#; s#^DATABASE_URL=.*#DATABASE_URL=sqlite://$work/rust.sqlite?mode=rwc#; s#^LARAVEL_PHP_URL=.*#LARAVEL_PHP_URL=http://127.0.0.1:$backend_port#; s#^LARAVEL_PHP_PATH=.*#LARAVEL_PHP_PATH=$work/backend#; s#^CACHE_STORE=.*#CACHE_STORE=memory#; s#^QUEUE_CONNECTION=.*#QUEUE_CONNECTION=sync#" "$work/rust/.env"
    (cd "$work/rust" && CARGO_TARGET_DIR="$work/target" cargo build 2>&1 | grep -E "^(warning|error)" -A7 | tee "$work/build.txt")
    ! grep -q "^error" "$work/build.txt"
    if grep -q "^LOST " "$work/expect.txt"; then
        expect_report >&2
        return 1
    fi
}

expect_report() {
    [ -s "$work/expect.txt" ] || return 0
    echo "native coverage versus tests/native/paymenter-expect.txt ($work/expect.txt):"
    sed 's/^/  /' "$work/expect.txt"
}

reset() {
    for side in php rust; do
        rm -f "$work/$side.sqlite" "$work/$side.sqlite-wal" "$work/$side.sqlite-shm"
        cp "$work/base.sqlite" "$work/$side.sqlite"
        sqlite3 "$work/$side.sqlite" < "$verify/db/seed.sql"
    done
    sh "$here/prepare-db.sh" "$work/php.sqlite" "$work/rust.sqlite"
    sqlite3 "$work/php.sqlite" "update settings set value='http://127.0.0.1:$php_port' where key='app_url';"
    sqlite3 "$work/rust.sqlite" "update settings set value='http://127.0.0.1:$rust_port' where key='app_url';"
    hash=$("$php" -r 'echo password_hash("resettoken123", PASSWORD_BCRYPT, ["cost"=>10]);')
    now=$(date -u '+%Y-%m-%d %H:%M:%S')
    for side in php rust; do
        sqlite3 "$work/$side.sqlite" "delete from password_reset_tokens; insert into password_reset_tokens values ('alice@example.test','$hash','$now');"
    done
    for dir in php backend rust; do
        find "$work/$dir/storage/framework/sessions" "$work/$dir/storage/framework/cache/data" -mindepth 1 ! -name .gitignore -delete 2>/dev/null || true
    done
}

serve() {
    stop
    binary=$(sed -n 's/^name = "\(.*\)"/\1/p' "$work/rust/Cargo.toml" | head -1)
    for side in php:$php_port:php backend:$backend_port:rust; do
        dir=${side%%:*}; rest=${side#*:}; port=${rest%%:*}; db=${rest#*:}
        (cd "$work/$dir/public" && APP_DEBUG=false PHP_CLI_SERVER_WORKERS=4 DB_DATABASE="$work/$db.sqlite" nohup "$php" -d upload_max_filesize=16M -d post_max_size=16M \
            -S "127.0.0.1:$port" ../vendor/laravel/framework/src/Illuminate/Foundation/resources/server.php > "$work/$dir.log" 2>&1 &)
    done
    profile="${1:-debug}"
    (cd "$work/rust" && env ${LW_RUST_STACK:+RUST_MIN_STACK=$LW_RUST_STACK} nohup "$work/target/$profile/$binary" serve --host 127.0.0.1 --port "$rust_port" > "$work/rust.log" 2>&1 &)
    for _ in $(seq 60); do
        sleep 1
        up=0
        for port in "$php_port" "$rust_port" "$backend_port"; do
            curl -s -o /dev/null "http://127.0.0.1:$port/up" && up=$((up + 1))
        done
        [ "$up" = 3 ] && return 0
    done
    echo "servers did not start; see $work/*.log" >&2
    return 1
}

protocol() {
    stop; reset; serve
    LW_PHP="http://127.0.0.1:$php_port" LW_RUST="http://127.0.0.1:$rust_port" LW_PHP_DB="$work/php.sqlite" LW_RUST_DB="$work/rust.sqlite" \
        LW_PHP_STORAGE="$work/php/storage/app" LW_RUST_STORAGE="$work/rust/storage/app/private" \
        python3 -u "$here/diff.py" "$here/scenarios.json" > "$work/protocol.txt" 2>&1 || true
}

flow() {
    stop; reset
    if [ -n "$3" ]; then
        sqlite3 "$work/php.sqlite" < "$3"; sqlite3 "$work/rust.sqlite" < "$3"
    fi
    serve
    LW_PHP_APP="$work/php" sh "$here/compare-native.sh" "$1" "http://127.0.0.1:$php_port" "http://127.0.0.1:$rust_port" "$work/php.sqlite" "$work/rust.sqlite" "$2" > "$work/$1.txt" 2>&1 || true
}

flows() {
    flow flow.js "select first_name, last_name, email, email_verified_at is null, password like '\$2y\$%' from users where id = 2; select count(*) from password_reset_tokens; select count(*), sum(expires_at is null) from user_sessions where user_id = 2;"
    flow flow-native.js "select id, read_at is not null from notifications where user_id = 2 order by id; select count(*) from user_sessions where user_id = 2;"
    flow flow-expired.js ""
}

shop() {
    stop; reset; serve
    LW_PHP_APP="$work/php" LW_PHP="http://127.0.0.1:$php_port" LW_RUST="http://127.0.0.1:$rust_port" LW_PHP_DB="$work/php.sqlite" LW_RUST_DB="$work/rust.sqlite" \
        LW_PHP_STORAGE="$work/php/storage/app" LW_RUST_STORAGE="$work/rust/storage/app/private" \
        python3 -u "$here/diff.py" "$repo/tests/native/checkout-cases.json" > "$work/checkout.txt" 2>&1 || true
    orders="select id, user_id, currency_code from orders where id > 4 order by id; select id, status, order_id, product_id, user_id, quantity, price, plan_id, coupon_id, expires_at is not null from services where id > 8 order by id; select id, user_id, status, number, date(due_at) from invoices where id > 23 order by id; select invoice_id, price, quantity, description, reference_type, reference_id from invoice_items where invoice_id > 23 order by id; select id, stock from products order by id; select count(*) from carts; select count(*) from cart_items;"
    for f in shop.js locale.js products.js; do
        flow "$f" "$orders" "$verify/db/shop.sql"
    done
}

client() {
    flow client.js "select id, user_id, currency_code, status from invoices where id > 23 order by id; select invoice_id, price, quantity, description, reference_type from invoice_items where invoice_id > 23 order by id; select user_id, currency_code, amount from credits order by id; select id, status from tickets order by id; select ticket_id, user_id, message from ticket_messages order by id; select a.ticket_message_id, a.filename, a.mime_type, a.filesize from ticket_message_attachments a order by a.id; select service_id, type, reason from service_cancellations order by id; select id, status from services order by id;" "$verify/db/client.sql"
    for side in php:php/storage/app rust:rust/storage/app/private; do
        for f in $(sqlite3 "$work/${side%%:*}.sqlite" "select path from ticket_message_attachments order by id"); do sha1sum < "$work/${side#*:}/$f"; done > "$work/client-${side%%:*}.sha"
    done
    if cmp -s "$work/client-php.sha" "$work/client-rust.sha"; then echo "stored files: SAME" >> "$work/client.js.txt"; else echo "stored files: DIFF" >> "$work/client.js.txt"; fi
    flow account.js "select id, email, email_verified_at is not null, tfa_secret is not null from users where id >= 2 order by id; select user_id, subject, \"to\" from email_logs where subject not like 'New login%' order by id;" "$verify/db/account.sql"
}

stack() {
    (cd "$work/rust" && CARGO_TARGET_DIR="$work/target" cargo build --release 2>&1 | grep -E "^(warning|error)" -A7 | tee "$work/build-release.txt")
    : > "$work/stack.txt"
    python3 -c "import json, sys; cases = json.load(open(sys.argv[1])); json.dump({k: cases[k] for k in ('paid_checkout', 'coupon_checkout', 'config_options_checkout')}, open(sys.argv[2], 'w'))" "$repo/tests/native/checkout-cases.json" "$work/stack-cases.json"
    for run in debug:1966080 release:1048576; do
        profile=${run%%:*}; size=${run#*:}
        stop; reset
        LW_RUST_STACK=$size serve "$profile"
        LW_PHP_APP="$work/php" LW_PHP="http://127.0.0.1:$php_port" LW_RUST="http://127.0.0.1:$rust_port" LW_PHP_DB="$work/php.sqlite" LW_RUST_DB="$work/rust.sqlite" \
            python3 "$here/diff.py" "$work/stack-cases.json" > "$work/stack-checkout-$profile.txt" 2>&1 || true
        if python3 "$here/pages.py" "http://127.0.0.1:$rust_port" /dashboard /cart /products/shop /products/shop/paid-box /services /invoices /account > "$work/stack-$profile.txt" 2>&1 \
            && grep -q "^TOTAL" "$work/stack-checkout-$profile.txt" && ! grep -q "overflowed its stack" "$work/rust.log"; then
            echo "$profile with a $size byte stack: ok" >> "$work/stack.txt"
        else
            echo "$profile with a $size byte stack: FAILED ($(tr '\n' ' ' < "$work/stack-$profile.txt"))" >> "$work/stack.txt"
        fi
    done
}

summary() {
    echo "generated app: $work/rust (native report $work/native.log, build $work/build.txt)"
    expect_report
    echo "protocol ($work/protocol.txt):"
    if grep -q "^TOTAL DIFFERENCES" "$work/protocol.txt"; then
        grep "^== " "$work/protocol.txt" | sed 's/^/  /'
        grep "^TOTAL" "$work/protocol.txt" | sed 's/^/  /'
    else
        echo "  FAILED"; tail -5 "$work/protocol.txt" | sed 's/^/  /'
    fi
    if [ -s "$work/checkout.txt" ]; then
        echo "checkout differential ($work/checkout.txt):"
        grep -E "^== |^TOTAL" "$work/checkout.txt" | sed 's/^/  /'
    fi
    for f in shop.js locale.js products.js; do
        [ -s "$work/$f.txt" ] || continue
        echo "browser $f ($work/$f.txt):"
        grep -E "^steps |^database rows" "$work/$f.txt" | sed 's/^/  /'
    done
    if [ -s "$work/stack.txt" ]; then
        echo "stack ($work/stack.txt):"
        sed 's/^/  /' "$work/stack.txt"
    fi
    for f in flow.js flow-native.js flow-expired.js client.js account.js; do
        echo "browser $f ($work/$f.txt):"
        if grep -q "^steps " "$work/$f.txt"; then
            grep -E "^steps |^database rows|^stored files" "$work/$f.txt" | sed 's/^/  /'
        else
            echo "  FAILED"; grep -E "Error|waiting for" "$work/$f.txt" | head -3 | sed 's/^/  /'
        fi
    done
}

case "${1:-all}" in
    all) build; protocol; flows; shop; client; stack; [ -n "$LW_KEEP" ] || stop; summary ;;
    build) build ;;
    reset) reset ;;
    serve) stop; reset; serve ;;
    protocol) protocol; [ -n "$LW_KEEP" ] || stop; summary ;;
    flows) flows; [ -n "$LW_KEEP" ] || stop; summary ;;
    shop) shop; [ -n "$LW_KEEP" ] || stop; summary ;;
    client) client; [ -n "$LW_KEEP" ] || stop; summary ;;
    stack) stack; [ -n "$LW_KEEP" ] || stop; summary ;;
    stop) stop ;;
    *) usage; exit 1 ;;
esac
