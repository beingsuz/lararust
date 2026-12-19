import html, json, os, re, sys, urllib.request, urllib.parse, http.cookiejar

PHP = os.environ.get("LW_PHP", "http://127.0.0.1:8211")
RUST = os.environ.get("LW_RUST", "http://127.0.0.1:8212")
DATABASES = {PHP: os.environ.get("LW_PHP_DB", "/tmp/lw-php.sqlite"), RUST: os.environ.get("LW_RUST_DB", "/tmp/lw-rust.sqlite")}

STORAGE = {PHP: os.environ.get("LW_PHP_STORAGE", ""), RUST: os.environ.get("LW_RUST_STORAGE", "")}

def content_bytes(content):
    import base64
    if content.startswith("b64:"):
        return base64.b64decode(content[4:])
    if content.startswith("repeat:"):
        _, count, char = content.split(":", 2)
        return char.encode() * int(count)
    return content.encode()

def multipart(files):
    import base64, uuid
    boundary = uuid.uuid4().hex
    body = b""
    for name, content in files:
        data = content_bytes(content)
        body += (f"--{boundary}\r\nContent-Disposition: form-data; name=\"files[]\"; filename=\"{name}\"\r\n"
                 f"Content-Type: application/octet-stream\r\n\r\n").encode() + data + b"\r\n"
    body += f"--{boundary}--\r\n".encode()
    return body, boundary

class NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, *args, **kwargs):
        return None

class Client:
    def __init__(self, base):
        self.base = base
        self.fresh()
        self.snapshots = {}

    def fresh(self):
        self.jar = http.cookiejar.CookieJar()
        jar = urllib.request.HTTPCookieProcessor(self.jar)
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

def scrub(s):
    s = s.replace(PHP, "BASE").replace(RUST, "BASE")
    s = s.replace(PHP.replace("/", "\\/"), "BASE").replace(RUST.replace("/", "\\/"), "BASE")
    s = re.sub(r'[0-9a-f]{8}:(/?)[A-Za-z0-9]{40}\.bin', r'SIG:\1TMP.bin', s)
    s = re.sub(r'[A-Za-z0-9]{40}\.bin', 'TMP.bin', s)
    s = re.sub(r'expires=\d+', 'expires=E', s)
    s = re.sub(r'signature=[0-9a-f]{64}', 'signature=S', s)
    return s

def norm_html(s):
    s = scrub(s)
    for component in set(re.findall(r'wire:id="([^"]+)"', s)):
        s = s.replace(component, "I")
    s = re.sub(r'wire:snapshot="[^"]*"', 'wire:snapshot="S"', s)
    s = re.sub(r'wire:effects="[^"]*"', 'wire:effects="E"', s)
    s = re.sub(r'wire:id="[^"]*"', 'wire:id="I"', s)
    s = re.sub(r'wire:key="lw-[^"]*"', 'wire:key="lw-K"', s)
    s = re.sub(r"Livewire\.find\('[A-Za-z0-9]{20}'\)", "Livewire.find('I')", s)
    s = re.sub(r'\s+', ' ', s)
    s = re.sub(r'> <', '><', s)
    s = re.sub(r' />', '/>', s)
    s = re.sub(r'(<[A-Za-z][^<>"]*(?:"[^"]*"[^<>"]*)*?) +>', r'\1>', s)
    return s.strip()

def upload(c, index, prop, files, multiple=True):
    infos = [{"name": n, "size": len(content_bytes(b)), "type": ""} for n, b in files]
    started = c.update(index, {}, [{"method": "_startUpload", "params": [prop, infos, multiple]}])
    url = started["effects"]["dispatches"][0]["params"]["url"]
    body, boundary = multipart(files)
    req = urllib.request.Request(url, data=body, headers={"Content-Type": f"multipart/form-data; boundary={boundary}",
                                 "Accept": "application/json", "X-CSRF-TOKEN": c.token, "X-Requested-With": "XMLHttpRequest"})
    try:
        res = c.poster.open(req)
        status, text = res.status, res.read().decode()
    except urllib.error.HTTPError as e:
        status, text = e.code, e.read().decode()
    sent = {"status": status}
    if status // 100 == 2:
        paths = json.loads(text)["paths"]
        sent["paths"] = paths
        finished = c.update(index, {}, [{"method": "_finishUpload", "params": [prop, paths, multiple, True]}])
    else:
        if status == 422:
            sent["errors"] = json.loads(text).get("errors")
        finished = c.update(index, {}, [{"method": "_uploadErrored", "params": [prop, text if status == 422 else None, multiple]}])
    return [started, sent, finished]

def norm(value):
    if isinstance(value, str):
        return scrub(value)
    if isinstance(value, dict):
        out = {}
        for k, v in value.items():
            if k.startswith("filament") or k == "checksum":
                continue
            if k in ("id", "livewireId") and isinstance(v, str):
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
            if step[0] == "query":
                import sqlite3, hashlib
                db = sqlite3.connect(DATABASES[base])
                rows = [list(r) for r in db.execute(step[1]).fetchall()]
                db.close()
                if len(step) > 2:
                    for row in rows:
                        data = open(os.path.join(STORAGE[base], row[step[2]]), "rb").read()
                        row[step[2]] = hashlib.sha1(data).hexdigest()
                steps.append({"query": step[1], "rows": rows})
                continue
            if step[0] == "remove":
                _, index, prop, position = step
                snapshot = json.loads(c.order[index][1])
                items = snapshot["data"][prop][0]
                if position >= len(items):
                    steps.append({"remove": position, "missing": len(items)})
                    continue
                filename = items[position][0].split(":")[-1]
                steps.append(norm(c.update(index, {}, [{"method": "_removeUpload", "params": [prop, filename]}])))
                continue
            if step[0] == "upload":
                steps.append(norm(upload(c, *step[1:])))
                continue
            if step[0] == "cookie":
                import subprocess
                php = os.environ.get("LARARUST_PHP", os.path.expanduser("~/Documents/GitHub/lararust/tools/php/php"))
                script = os.path.join(os.path.dirname(os.path.abspath(__file__)), "cookie.php")
                value = subprocess.run([php, script, os.environ["LW_PHP_APP"], step[1], step[2]], capture_output=True, text=True, check=True).stdout
                host = urllib.parse.urlparse(base).hostname
                c.jar.set_cookie(http.cookiejar.Cookie(0, step[1], value, None, False, host, False, False, "/", True, False, None, False, None, None, {}))
                continue
            if step[0] == "flush":
                if base == PHP:
                    import subprocess
                    php = os.environ.get("LARARUST_PHP", os.path.expanduser("~/Documents/GitHub/lararust/tools/php/php"))
                    subprocess.run([php, "artisan", "cache:clear"], cwd=os.environ["LW_PHP_APP"], capture_output=True, check=True)
                continue
            if step[0] == "jar":
                steps.append({"jar": sorted(k.name for k in c.jar if k.name in step[1:])})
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
