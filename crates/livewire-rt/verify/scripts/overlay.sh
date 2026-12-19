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
sed -i 's|crate::livewire::provider::<crate::livewire::Components>()|crate::livewire::provider::<(crate::livewire::Components, crate::components::Components)>().persistent_middleware(\&["account", "probe/widgets"], crate::livewire::signed_in)|' "$app/src/app.rs"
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
    route.get("/account", crate::http::handlers::probes::account).middleware(laravel::auth::Authenticate::via::<crate::auth::UserSessions>());
"""
if "/probe/counter" not in code:
    code = code.replace("    crate::livewire::routes(route);", routes + "    crate::livewire::routes(route);", 1)
open(path, "w").write(code)
PY
