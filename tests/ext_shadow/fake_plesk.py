import itertools
import json
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

clients = {"33": {"id": 33, "guid": "guid-33", "login": "ada"}}
domains = {}
ids = itertools.count(100)


class Handler(BaseHTTPRequestHandler):
    def reply(self, status, payload):
        body = json.dumps(payload).encode()
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def payload(self):
        length = int(self.headers.get("Content-Length") or 0)
        return json.loads(self.rfile.read(length) or b"{}")

    def do_GET(self):
        if self.path == "/api/v2/server":
            return self.reply(200, {"hostname": "plesk.local", "panel_version": "18.0.61"})
        if self.path.startswith("/api/v2/clients/"):
            client = clients.get(self.path.rsplit("/", 1)[1])
            if client:
                return self.reply(200, client)
            return self.reply(404, {"code": 0, "message": "Client not found"})
        self.reply(404, {"code": 0, "message": "Not found"})

    def do_POST(self):
        data = self.payload()
        if self.path == "/api/v2/clients":
            cid = next(ids)
            clients[str(cid)] = {"id": cid, "guid": f"guid-{cid}", "login": data.get("login")}
            return self.reply(201, clients[str(cid)])
        if self.path == "/api/v2/domains":
            if str(data.get("name", "")).startswith("fail"):
                return self.reply(422, {"code": 1013, "message": "Domain name is invalid"})
            did = next(ids)
            domains[str(did)] = data
            return self.reply(201, {"id": did, "guid": f"dguid-{did}"})
        self.reply(404, {"code": 0, "message": "Not found"})

    def do_PUT(self):
        self.payload()
        parts = self.path.split("/")
        if len(parts) == 6 and parts[3] == "domains" and parts[5] == "status" and parts[4] in domains:
            return self.reply(200, {"status": "success"})
        self.reply(404, {"code": 0, "message": "Domain not found"})

    def do_DELETE(self):
        did = self.path.rsplit("/", 1)[1]
        if self.path.startswith("/api/v2/domains/") and domains.pop(did, None) is not None:
            return self.reply(200, {"id": int(did)})
        self.reply(404, {"code": 0, "message": "Domain not found"})

    def log_message(self, *args):
        pass


ThreadingHTTPServer(("127.0.0.1", int(sys.argv[1])), Handler).serve_forever()
