#!/bin/sh
[ -f /tmp/lw-rust.pid ] && kill "$(cat /tmp/lw-rust.pid)" 2>/dev/null
sleep 1
cd /tmp/native-livewire-out
nohup ./target/debug/paymenter-src serve --host 127.0.0.1 --port 8212 > /tmp/lw-rust.log 2>&1 &
echo $! > /tmp/lw-rust.pid
sleep 3
