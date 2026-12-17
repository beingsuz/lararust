#!/bin/sh
set -e
root="$HOME/Documents/GitHub"
export LARARUST_PHP="$root/lararust/tools/php/php"
cargo build -q --release --manifest-path "$root/lararust/Cargo.toml"
if [ -d "$root/paymenter-rs/target" ]; then mv "$root/paymenter-rs/target" /tmp/paymenter-rs-target; fi
rm -rf "$root/paymenter-rs"
cd "$root"
"$root/lararust/target/release/lararust" scaffold paymenter-src paymenter-rs > /tmp/scaffold.log 2>&1
if [ -d /tmp/paymenter-rs-target ]; then mv /tmp/paymenter-rs-target "$root/paymenter-rs/target"; fi
cd "$root/paymenter-rs"
cargo build --message-format=short 2>&1 | grep -E "^(src|database)/.*error|^error" > /tmp/pm-errors.txt || true
wc -l < /tmp/pm-errors.txt
