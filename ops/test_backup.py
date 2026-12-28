import base64
from contextlib import contextmanager
import hashlib
import hmac
import http.cookiejar
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import secrets
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid

from test_legacy_links import address
from test_migration import check


def private(path, value):
    path.write_text(value)
    path.chmod(0o600)
    return str(path)


@contextmanager
def process(command, home, env, addr, route):
    with (home / "trace").open("ab") as log:
        proc = subprocess.Popen(command, cwd=home, env=env, stdout=log, stderr=log)
        try:
            for _ in range(250):
                check(proc.poll() is None, "startup")
                try:
                    with urllib.request.urlopen("http://" + addr + route, timeout=1):
                        break
                except OSError:
                    time.sleep(0.1)
            else:
                raise RuntimeError("startup timeout")
            yield
        finally:
            proc.terminate()
            proc.wait(timeout=15)


@contextmanager
def alerts():
    events = []

    class Sink(BaseHTTPRequestHandler):
        def do_POST(self):
            events.append(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            self.send_response_only(204)
            self.end_headers()

    with HTTPServer(("127.0.0.1", 0), Sink) as server:
        thread = threading.Thread(target=server.serve_forever)
        thread.start()
        try:
            yield f"http://127.0.0.1:{server.server_port}/alert", events
        finally:
            server.shutdown()
            thread.join()


def run(directory):
    with tempfile.TemporaryDirectory() as work, alerts() as (endpoint, events):
        root = Path(work)
        master, recovery, admin, receiver, key = [secrets.token_hex(32) for _ in range(5)]
        password = secrets.token_urlsafe(27) + "Aa9!"
        journal = root / "external"
        journal.mkdir()
        source = root / "source"
        store = root / "store"
        peer = root / "peer"
        restore = root / "restore"
        a, b, controller = address(), address(), address()
        env = dict(PATH=os.environ["PATH"], HOME=work, DIDVAN_MASTER_KEY=master,
                   DIDVAN_RECOVERY_KEY_FILE=private(root / "recovery.key", recovery),
                   DIDVAN_REVOCATION_LOG=str(journal / "revoked.enc"),
                   DIDVAN_INIT_USERNAME="bootstrap", DIDVAN_INIT_PASSWORD=password)
        data = json.loads((Path(__file__).resolve().parents[1] / "crates/didvan-server/tests/fixtures/pasarguard-normalized.json").read_text())
        data["users"][0].update(created_at="2026-01-01T00:00:00Z")
        data["users"][1].update(status="active", used_traffic=700, data_limit_reset_strategy="no_reset")
        data["users"].append(dict(data["users"][1], id=3, username="third"))
        data["legacy_subscriptions"] = dict(issued_through="2026-12-01T00:00:00Z", key_sha256=hashlib.sha256(key.encode()).hexdigest())
        inp = private(root / "input.json", json.dumps(data))
        command = [directory / "didvan-migrate", "pasarguard", "--source", inp, "--target", source]
        plan = json.loads(subprocess.check_output(command, env=env))
        subprocess.check_output([*command, "--confirm", plan["confirmation"]], env=env)
        del env["DIDVAN_INIT_USERNAME"], env["DIDVAN_INIT_PASSWORD"]
        server_env = dict(env, DIDVAN_LISTEN=controller, DIDVAN_ZURVAN_BIN="/nonexistent/zurvan",
                          DIDVAN_ZURVAN_API="http://127.0.0.1:1",
                          DIDVAN_LINKS_CONFIG=private(root / "links.json", json.dumps(dict(
                              key_file=private(root / "sign.key", key), bases=["https://old.invalid/sub"]))))
        with sqlite3.connect(source / "didvan.db") as db:
            uid, native = db.execute("SELECT id,sub_token FROM users WHERE username='other'").fetchone()
            local = str(uuid.uuid4())
            inbound = str(uuid.uuid4())
            stamp = "2026-01-01T00:00:00Z"
            db.execute("INSERT INTO nodes(id,name,address,api_port,is_local,created_at) VALUES(?,?,?,?,1,?)",
                       (local, "test", "127.0.0.1", 9090, stamp))
            db.execute("INSERT INTO inbounds(id,node_id,tag,protocol,port,listen,allow_all_users,created_at,updated_at) VALUES(?,?,?,?,?,'127.0.0.1',1,?,?)",
                       (inbound, local, "test", "vless", 8443, stamp, stamp))
            db.execute("INSERT INTO host_profiles(id,inbound_id,priority,profile) VALUES(?,?,1,?)",
                       (str(uuid.uuid4()), inbound, json.dumps(dict(remark="local", addresses=["127.0.0.1"]))))
            db.execute("INSERT INTO settings VALUES ('lab', 'private-marker',CURRENT_TIMESTAMP)")
        db.close()
        common = dict(keep=2, admin_token_file=private(root / "admin.key", admin))
        tokenfile = private(root / "peer.key", receiver)
        send = dict(common, alert_url=endpoint, store=str(store), source=str(source), restore_root=str(root / "scratch"), listen=a,
                    runtime_files={"links.json":server_env["DIDVAN_LINKS_CONFIG"],
                                   "fullchain.pem":private(root / "cert.pem", "test-certificate-marker")},
                    remote=dict(url="http://" + b, token_file=tokenfile))
        receive = dict(common, store=str(peer), restore_root=str(restore), listen=b, receiver_token_file=tokenfile)
        binary = directory / "didvan-backup"

        def service(name, spec):
            cfg = private(root / (name + ".json"), json.dumps(spec))
            return process([binary, "serve", "--config", cfg], root, env, spec["listen"], "/health")

        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}),
                                             urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

        def request(addr, route, status=200, data=None, token=admin, method=None, extra=None):
            headers = dict(extra or {})
            if token:
                headers["Authorization"] = "Bearer " + token
            if isinstance(data, dict):
                data = json.dumps(data).encode()
                headers["Content-Type"] = "application/json"
            req = urllib.request.Request("http://" + addr + route, data, headers, method=method)
            try:
                response = opener.open(req, timeout=45)
            except urllib.error.HTTPError as error:
                response = error
            with response:
                check(response.code == status, f"expected {status} got {response.code}")
                body = response.read()
                if "application/json" in response.headers.get("Content-Type", ""):
                    return json.loads(body)
                return body

        def link(n):
            payload = base64.urlsafe_b64encode(f"v3,{n},1767312001".encode()).rstrip(b"=")
            return "/sub/" + (payload + b"." + base64.urlsafe_b64encode(hmac.digest(key.encode(), payload, "sha256")).rstrip(b"=")).decode()

        with process([directory / "didvan-server"], source, server_env, controller, "/live"), service("send", send):
            request(a, "/api/status", 401, token=None)
            request(a, "/api/status", 401, token=receiver)
            request(a, "/api/create", 400, data={})
            first = request(a, "/api/status")
            check(first["last_local"] and not first["last_remote"] and first["error"], "offsite failure")
            check(len(events) == 1 and set(events[0]) == {"event", "code", "time"}
                  and events[0]["event"] == "backup_failed" and events[0]["code"] == "upload", "alert")
            print("PASS independent authentication, remote failure webhook and durable local backup")
            with service("receive", receive):
                request(a, "/api/schedule", data=dict(interval_minutes=60, keep=2), method="PUT")
                for _ in range(100):
                    info = request(a, "/api/status")
                    if info["last_remote"]:
                        break
                    time.sleep(0.2)
                check(info["last_remote"], "scheduled backup")
                request(a, "/api/schedule", data=dict(interval_minutes=0, keep=2), method="PUT")
                result = request(a, "/api/create", data={})
                check(len(request(a, "/api/status")["files"]) == 2, "retention")
                name = request(b, "/api/status")["files"][0]["file"]
                route = "/api/files/" + name
                raw = request(b, route)
                check(hashlib.sha256(raw).hexdigest() == result["sha256"] and b"private-marker" not in raw, "readback")
                request(b, "/inbox/" + "a" * 64, 401, data=raw, method="PUT")
                request(b, "/api/import", 400, data=raw[:-3], method="PUT")
                checked = request(b, route + "/verify", data={})
                check(checked["locked"] == 0 and checked["links"] == 3, "journal")
                reviewed = request(b, route + "/plan", data={})
                print("PASS schedule, retention, authenticated transfer, byte readback and temporary SQLite restore")
                profile = request(controller, link(3), token=None, extra={"Host": "old.invalid"})
                journal_path = Path(env["DIDVAN_REVOCATION_LOG"])
                previous = journal_path.read_bytes()
                login = request(controller, "/api/v1/auth/login", token=None, data=dict(username="bootstrap", password=password))
                request(controller, "/api/v1/users/bulk", 502, token=None, data=dict(ids=[uid], action="revoke_sub"),
                        extra={"X-CSRF-Token": login["csrf_token"]})
        source.rename(root / "lost-disk")
        with service("receive", receive):
            current = journal_path.read_bytes()
            journal_path.write_bytes(previous)
            stale = request(b, route + "/plan", data={})
            check(stale["locked"] == 3 and not stale["journal"], "stale log did not lock accounts")
            print("PASS stale journal locked all accounts")
            journal_path.write_bytes(current)
            request(b, route + "/restore", 400, data=dict(confirmation=reviewed["confirmation"]))
            reviewed = request(b, route + "/plan", data={})
            check(reviewed["locked"] == 1 and reviewed["journal"], "post-backup revocation")
            restored = request(b, route + "/restore", data=dict(confirmation=reviewed["confirmation"]))
            check(restored["status"] == "verified", "publish")
            request(b, route + "/restore", 400, data=dict(confirmation=reviewed["confirmation"]))
            print("PASS stale approval refused, verified clean restore", restored["duration_ms"], "ms")
        dest = next(item for item in restore.iterdir() if item.is_dir())
        check((dest / "runtime" / "fullchain.pem").read_text() == "test-certificate-marker" and
              (dest / "runtime" / "links.json").read_bytes() == Path(server_env["DIDVAN_LINKS_CONFIG"]).read_bytes(),
              "runtime configuration")
        with sqlite3.connect(dest / "didvan.db") as db:
            check(db.execute("SELECT count(*) FROM admin_sessions").fetchone()[0] == 0, "admin session restored")
            check(db.execute("SELECT status,sub_token FROM users WHERE id=?", (uid,)).fetchone()[0] == "disabled", "unsafe")
            check(db.execute("SELECT count(*) FROM users WHERE sub_token=?", (native,)).fetchone()[0] == 0, "old token")
            check(db.execute("SELECT status,traffic_used_bytes,traffic_limit_bytes FROM users WHERE username='offline'").fetchone()
                  == ("disabled", 700, 1000), "usage drift")
        db.close()
        with process([directory / "didvan-server"], dest, server_env, controller, "/live"):
            request(controller, link(2), 404, token=None, extra={"Host": "old.invalid"})
            check(request(controller, link(3), token=None, extra={"Host": "old.invalid"}) == profile, "valid old link changed")
        print("PASS independent revocations after controller loss, preserved active link, runtime files and disabled user at 700/1000 bytes")
        for value in (admin, master, key, recovery, receiver, native, password):
            check(value.encode() not in (root / "trace").read_bytes(), "secret logged")


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
