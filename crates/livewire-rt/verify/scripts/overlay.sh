#!/bin/sh
set -e
app="$1"
here="$(cd "$(dirname "$0")/.." && pwd)"
cp -r "$here/app/src/components" "$app/src/"
cp "$here/app/src/http/handlers/probes.rs" "$app/src/http/handlers/"
mkdir -p "$app/resources/views"
cp -r "$here/app/resources/views/probe" "$here/app/resources/views/paymenter" "$app/resources/views/"
grep -qx "pub mod components;" "$app/src/lib.rs" || sed -i '1i pub mod components;' "$app/src/lib.rs"
grep -qx "pub mod probes;" "$app/src/http/handlers/mod.rs" || echo "pub mod probes;" >> "$app/src/http/handlers/mod.rs"
python3 - "$app/src/app.rs" "$app/src/php_session.rs" <<'PY'
import re, sys
app, session = sys.argv[1], sys.argv[2]
code = open(app).read()
if "crate::components::Components" not in code:
    code, count = re.subn(r"crate::livewire::provider::<(.+?)>\(\)", r'crate::livewire::provider::<(\1, crate::components::Components)>().persistent_middleware(&["probe/widgets"], crate::livewire::signed_in)', code, count=1)
    if count != 1:
        sys.exit("overlay: no Livewire provider in " + app)
    open(app, "w").write(code)
try:
    text = open(session).read()
except FileNotFoundError:
    sys.exit(0)
if "crate::components::Components" not in text:
    text, count = re.subn(r"forward_foreign_updates::<(.+?)>\(", r"forward_foreign_updates::<(\1, crate::components::Components)>(", text, count=1)
    open(session, "w").write(text)
PY
python3 - "$app/src/livewire/mod.rs" "$app/src/components" <<'PY'
import os, re, sys
generated = open(sys.argv[1]).read() if os.path.exists(sys.argv[1]) else ""
for name in os.listdir(sys.argv[2]):
    path = os.path.join(sys.argv[2], name)
    code = open(path).read()
    kept = [line for line in code.split("\n") if not ((m := re.match(r"livewire::records!\((\S+) =>", line)) and f"    {m.group(1)} =>" in generated)]
    open(path, "w").write("\n".join(kept))
PY
python3 - "$app/src/routes/web.rs" <<'PY'
import sys
path = sys.argv[1]
code = open(path).read()
routes = """    route.get("/probe/counter", crate::http::handlers::probes::counter);
    route.get("/probe/form", crate::http::handlers::probes::form);
    route.get("/probe/host", crate::http::handlers::probes::host);
    route.get("/probe/pager", crate::http::handlers::probes::pager);
    route.get("/probe/record", crate::http::handlers::probes::record);
    route.get("/probe/synths", crate::http::handlers::probes::synths);
    route.get("/probe/memo", crate::http::handlers::probes::memo);
    route.get("/probe/upload", crate::http::handlers::probes::upload);
    route.get("/probe/download", crate::http::handlers::probes::download);
    route.get("/probe/widgets", crate::http::handlers::probes::widgets).middleware(laravel::auth::Authenticate::via::<crate::auth::UserSessions>());
"""
if "/probe/counter" not in code:
    code = code.replace("    crate::livewire::routes(route);", routes + "    crate::livewire::routes(route);", 1)
open(path, "w").write(code)
PY
