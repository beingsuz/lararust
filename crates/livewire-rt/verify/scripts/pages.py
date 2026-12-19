import sys, re, json, html as H, urllib.request, http.cookiejar
base = sys.argv[1]
jar = http.cookiejar.CookieJar()
op = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))
page = op.open(base + '/login').read().decode()
m = re.search(r'<[^>]*wire:snapshot="([^"]+)"[^>]*wire:name="auth\.login"', page)
snapshot = H.unescape(m.group(1))
csrf = re.search(r'"csrf":"([^"]+)"', page).group(1)
uri = json.loads('"' + re.search(r'"uri":"([^"]+)"', page).group(1) + '"')
body = json.dumps({"_token": csrf, "components": [{"snapshot": snapshot, "updates": {"email": "alice@example.test", "password": "secret123"}, "calls": [{"path": "", "method": "submit", "params": []}]}]}).encode()
op.open(urllib.request.Request(uri, data=body, headers={'Content-Type': 'application/json', 'X-Livewire': '1'}))
failed = 0
for path in sys.argv[2:]:
    try:
        status = op.open(base + path).status
    except Exception as e:
        status = getattr(e, 'code', str(e))
    failed += status != 200
    print(path, status)
sys.exit(1 if failed else 0)
