#!/usr/bin/env python3
"""A tiny WebDAV server for trying sync on this computer: PROPFIND (depth 1), GET, PUT with
If-None-Match, MKCOL and DELETE, files kept in a folder. For testing only: no TLS, one user.

    python3 scripts/webdav-test-server.py /tmp/dav 8080 user password

The apps accept http:// only for this computer (localhost, 127.0.0.1). For the Android
emulator, run `adb reverse tcp:8080 tcp:8080` and use http://localhost:8080/.
"""
import base64, html, os, sys, urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

ROOT, PORT, USER, PASSWORD = sys.argv[1], int(sys.argv[2]), sys.argv[3], sys.argv[4]
EXPECTED = "Basic " + base64.b64encode(f"{USER}:{PASSWORD}".encode()).decode()


class Dav(BaseHTTPRequestHandler):
    def path_on_disk(self):
        rel = urllib.parse.unquote(urllib.parse.urlsplit(self.path).path).lstrip("/")
        root = os.path.realpath(ROOT)
        full = os.path.realpath(os.path.join(root, *[p for p in rel.split("/") if p]))
        if os.path.commonpath([root, full]) != root:  # works with \ on Windows too
            return None
        return full

    def reply(self, status, body=b"", ctype="application/octet-stream"):
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        # One request per connection, said out loud: without it a client may send the next request
        # on a connection this server has already closed ("response ended prematurely" on Windows).
        self.send_header("Connection", "close")
        if body:
            self.send_header("Content-Type", ctype)
        self.end_headers()
        self.wfile.write(body)

    def body(self):
        n = int(self.headers.get("Content-Length") or 0)
        return self.rfile.read(n) if n else b""

    def allowed(self):
        if self.headers.get("Authorization") != EXPECTED:
            self.body()
            self.reply(401)
            return None
        p = self.path_on_disk()
        if p is None:
            self.reply(403)
        return p

    def do_PROPFIND(self):
        p = self.allowed()
        if p is None:
            return
        self.body()
        if not os.path.isdir(p):
            return self.reply(404)
        base = urllib.parse.urlsplit(self.path).path.rstrip("/") + "/"
        items = [(base, True)] + [(base + urllib.parse.quote(n) + ("/" if os.path.isdir(os.path.join(p, n)) else ""), os.path.isdir(os.path.join(p, n))) for n in sorted(os.listdir(p)) if not n.startswith(".")]
        xml = '<?xml version="1.0"?><d:multistatus xmlns:d="DAV:">' + "".join(
            f'<d:response><d:href>{html.escape(h)}</d:href><d:propstat><d:prop><d:resourcetype>{"<d:collection/>" if d else ""}</d:resourcetype></d:prop><d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response>'
            for h, d in items) + "</d:multistatus>"
        self.reply(207, xml.encode(), "application/xml; charset=utf-8")

    def do_GET(self):
        p = self.allowed()
        if p is None:
            return
        if not os.path.isfile(p):
            return self.reply(404)
        with open(p, "rb") as f:
            self.reply(200, f.read())

    def do_PUT(self):
        p = self.allowed()
        if p is None:
            return
        data = self.body()
        if not os.path.isdir(os.path.dirname(p)):
            return self.reply(409)
        if self.headers.get("If-None-Match") == "*" and os.path.exists(p):
            return self.reply(412)
        existed = os.path.exists(p)
        tmp = p + ".part"
        with open(tmp, "wb") as f:
            f.write(data)
        os.replace(tmp, p)
        self.reply(204 if existed else 201)

    def do_MKCOL(self):
        p = self.allowed()
        if p is None:
            return
        self.body()
        if os.path.exists(p):
            return self.reply(405)
        if not os.path.isdir(os.path.dirname(p.rstrip("/"))):
            return self.reply(409)
        os.mkdir(p)
        self.reply(201)

    def do_DELETE(self):
        p = self.allowed()
        if p is None:
            return
        if not os.path.isfile(p):
            return self.reply(404)
        os.remove(p)
        self.reply(204)

    def log_message(self, fmt, *args):
        sys.stderr.write("%s %s\n" % (self.command, urllib.parse.unquote(self.path)))


os.makedirs(ROOT, exist_ok=True)
print(f"WebDAV test server on http://127.0.0.1:{PORT}/ serving {ROOT}", flush=True)
class Server(ThreadingHTTPServer):
    # The default backlog of 5 is too short for a client sending several requests at once over
    # new connections: Windows then refuses some of them outright.
    request_queue_size = 128


Server(("127.0.0.1", PORT), Dav).serve_forever()
