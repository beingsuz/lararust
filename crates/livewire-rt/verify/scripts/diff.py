import html, json, os, re, sys, urllib.request, http.cookiejar

PHP = os.environ.get("LW_PHP", "http://127.0.0.1:8211")
RUST = os.environ.get("LW_RUST", "http://127.0.0.1:8212")
DATABASES = {PHP: os.environ.get("LW_PHP_DB", "/tmp/lw-php.sqlite"), RUST: os.environ.get("LW_RUST_DB", "/tmp/lw-rust.sqlite")}

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

class Client:
    def __init__(self, base):
        self.base = base
        self.fresh()
        self.snapshots = {}

    def fresh(self):
        jar = urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar())
        self.opener = urllib.request.build_opener(jar)
        self.poster = urllib.request.build_opener(jar, NoRedirect)

    def get(self, path):
        body = self.opener.open(self.base + path).read().decode()
        self.token = re.search(r'data-csrf="([^"]*)"|"csrf":"([^"]*)"', body).group(1, 2)
        self.token = self.token[0] or self.token[1]
        found = []
        for m in re.finditer(r'wire:snapshot="([^"]*)"', body):
            snap = html.unescape(m.group(1))
            name = json.loads(snap)["memo"]["name"]
            found.append((name, snap))
        self.order = found
        return body, found

    def update(self, index, updates=None, calls=None):
        if isinstance(index, str):
            index = next(i for i, (n, _) in enumerate(self.order) if n == index)
        name, snap = self.order[index]
        payload = {"_token": self.token, "components": [{"snapshot": snap, "updates": updates or {}, "calls": calls or []}]}
        req = urllib.request.Request(self.base + "/paymenter/update", data=json.dumps(payload).encode(),
                                     headers={"Content-Type": "application/json", "X-Livewire": "1", "Referer": self.base + self.path})
        try:
            res = self.poster.open(req)
        except urllib.error.HTTPError as e:
            if e.code in (301, 302, 303):
                return {"status": e.code, "location": e.headers.get("Location", "").replace(self.base, "BASE")}
            return {"status": e.code}
        out = json.loads(res.read().decode())
        comp = out["components"][0]
        self.order[index] = (name, comp["snapshot"])
        return {"status": res.status, "snapshot": json.loads(comp["snapshot"]), "effects": comp["effects"], "assets": out.get("assets")}

def norm_html(s):
    s = re.sub(r'wire:snapshot="[^"]*"', 'wire:snapshot="S"', s)
    s = re.sub(r'wire:effects="[^"]*"', 'wire:effects="E"', s)
    s = re.sub(r'wire:id="[^"]*"', 'wire:id="I"', s)
    s = re.sub(r'wire:key="lw-[^"]*"', 'wire:key="lw-K"', s)
    s = re.sub(r'\s+', ' ', s)
    s = re.sub(r'> <', '><', s)
    return s.strip()

def norm(value):
    if isinstance(value, str):
        return value.replace(PHP, "BASE").replace(RUST, "BASE")
    if isinstance(value, dict):
        out = {}
        for k, v in value.items():
            if k.startswith("filament") or k == "checksum":
                continue
            if k == "id" and isinstance(v, str):
                v = "ID"
            if k == "origin":
                v = "ORIGIN"
            if k == "html":
                v = norm_html(v)
            if k == "children" and isinstance(v, dict):
                v = {("lw-K" if ck.startswith("lw-") else ck): [cv[0], "ID"] for ck, cv in v.items()}
            if k == "parent":
                v = ["ID", "lw-K" if v[1].startswith("lw-") else v[1]]
            out[k] = norm(v)
        return out
    if isinstance(value, list):
        return [norm(v) for v in value]
    return value

def page_view(body):
    if "<body>" in body:
        body = body[body.index("<body>"):]
        body = body[:body.index("<script")]
    else:
        body = body[body.index("<body"):]
        body = re.sub(r'<script.*?</script>', '', body, flags=re.S)
    return norm_html(body)

def run(scenario):
    results = []
    for base in (PHP, RUST):
        c = Client(base)
        steps = []
        for step in scenario:
            if step[0] == "sql":
                import sqlite3
                db = sqlite3.connect(DATABASES[base])
                db.executescript(step[1])
                db.commit()
                db.close()
                continue
            if step[0] == "fresh":
                order = c.order
                c.fresh()
                c.get(step[1])
                c.order = order
                continue
            if step[0] == "get":
                c.path = step[1]
                body, found = c.get(step[1])
                if len(step) > 2:
                    continue
                steps.append({"get": step[1], "page": page_view(body), "snapshots": [norm(json.loads(s)) for _, s in found],
                              "effects": [norm(json.loads(html.unescape(m))) for m in re.findall(r'wire:effects="([^"]*)"', body)]})
            else:
                _, index, updates, calls = step[:4]
                result = c.update(index, updates, calls)
                if "nohtml" in step[4:]:
                    result.get("effects", {}).pop("html", None)
                steps.append(norm(result))
        results.append(steps)
    return results

def diff(a, b, path=""):
    out = []
    if isinstance(a, dict) and isinstance(b, dict):
        for k in list(a) + [k for k in b if k not in a]:
            if k not in a: out.append(f"{path}.{k}: missing in php, rust={json.dumps(b[k])[:200]}")
            elif k not in b: out.append(f"{path}.{k}: missing in rust, php={json.dumps(a[k])[:200]}")
            else: out += diff(a[k], b[k], f"{path}.{k}")
    elif isinstance(a, list) and isinstance(b, list) and len(a) == len(b):
        for i, (x, y) in enumerate(zip(a, b)): out += diff(x, y, f"{path}[{i}]")
    elif a != b:
        out.append(f"{path}: php={json.dumps(a)[:300]} rust={json.dumps(b)[:300]}")
    return out

SCENARIOS = json.load(open(sys.argv[1]))
total = 0
for name, scenario in SCENARIOS.items():
    php, rust = run(scenario)
    problems = diff(php, rust)
    total += len(problems)
    print(f"== {name}: {len(scenario)} steps, {len(problems)} differences")
    for p in problems: print("  ", p)
    if os.environ.get("LW_DUMP"):
        json.dump({"php": php, "rust": rust}, open(f"{os.environ['LW_DUMP']}.{name}.json", "w"), indent=1)
    if "-v" in sys.argv:
        print(json.dumps(php, indent=1)[:6000])
print("TOTAL DIFFERENCES", total)
