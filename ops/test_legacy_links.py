import base64
import hashlib
import hmac
import http.cookiejar
import http.server
import json
import os
from pathlib import Path
import secrets
import shutil
import socket
import sqlite3
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid

from test_migration import check


def address():
    with socket.socket() as sock:
        sock.bind(("127.0.0.1", 0))
        return f"127.0.0.1:{sock.getsockname()[1]}"


class AgentProbe(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response_only(200 if self.path == "/health" and self.server.ready else 503)
        self.send_header("Content-Length", "0")
        self.end_headers()


def verify_guard(directory, root, env, sealed, uid, panel, links, path, revoked, agent):
    failed = root / "quarantined"
    checks = root / "checks.json"
    baseline = dict(panel=panel, links=links, agents=["127.0.0.1:" + str(agent.server_port)],
                    accounts=[dict(user_id=uid, used=700, total=1000, valid="https://old.invalid" + path,
                                   revoked="https://old.invalid/old/feed/" + revoked)])
    checks.write_text(json.dumps(baseline))
    checks.chmod(0o600)
    rollback = [directory / "didvan-migrate", "rollback", "--source", sealed, "--target", failed]
    token = json.loads(subprocess.check_output(rollback, env=env))["confirmation"]
    command = [sys.executable, Path(__file__).with_name("check_legacy_cutover.py"), checks, *rollback, "--confirm", token]

    def guard(expected):
        result = subprocess.run(command, env=env, capture_output=True, timeout=30)
        check((result.returncode == 0) == (expected == "checked") and
              json.loads(result.stdout)["status"] == expected, "preflight")
        check(path.encode() not in result.stdout + result.stderr and revoked.encode() not in result.stdout + result.stderr,
              "preflight token logged")

    agent.ready = True
    guard("checked")
    check(sealed.is_dir() and not failed.exists(), "success moved sealed candidate")
    baseline["accounts"][0]["used"] += 1
    checks.write_text(json.dumps(baseline))
    guard("quarantined")
    check(failed.is_dir() and not sealed.exists(), "usage mismatch did not quarantine")
    failed.rename(sealed)
    baseline["accounts"][0]["used"] -= 1
    checks.write_text(json.dumps(baseline))
    agent.ready = False
    guard("quarantined")
    check(failed.is_dir() and not sealed.exists(), "failed check did not quarantine")
    failed.rename(sealed)
    db = sqlite3.connect(sealed / "didvan.db")
    db.execute("UPDATE users SET traffic_used_bytes=traffic_used_bytes+1")
    db.commit()
    db.close()
    guard("reconcile")
    check(sealed.is_dir() and not failed.exists(), "moved changed candidate")
    print("PASS staged checks, automatic quarantine on usage mismatch and simulated agent failure, rollback refused after writes")


def run(directory, core):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        target = root / "candidate"
        source = root / "source.json"
        key = secrets.token_hex(32).encode()
        keyfile = root / "test.key"
        keyfile.write_bytes(key)
        keyfile.chmod(0o600)
        password = secrets.token_urlsafe(27) + "Aa9!"
        env = dict(PATH=os.environ["PATH"], HOME=work, DIDVAN_MASTER_KEY=secrets.token_hex(32),
                   DIDVAN_INIT_USERNAME="bootstrap", DIDVAN_INIT_PASSWORD=password)
        users = [dict(id=i, username=f"user{i}", admin_id=7, status=status,
                      data_limit=1000, used_traffic=700, expire=None, created_at="2026-01-01T00:00:00Z",
                      data_limit_reset_strategy="no_reset", sub_revoked_at="2026-01-02T00:00:00.001Z",
                      proxy_settings={}) for i, status in enumerate(["active", "disabled"], 1)]
        original_uuid = str(uuid.uuid4())
        users[0]["proxy_settings"] = dict(vless=dict(id=original_uuid))
        port = int(address().split(":")[1])
        source.write_text(json.dumps(dict(source_panel="PasarGuard", schema_version="5.6.0",
                                          engine="SQLite", admins=[dict(id=7, username="owner")],
                                          legacy_subscriptions=dict(issued_through="2026-01-03T00:00:00Z",
                                                                    key_sha256=hashlib.sha256(key).hexdigest()),
                                          nodes=[dict(id=4, name="local", address="127.0.0.1", api_port=9090, port=port)],
                                          inbounds=[dict(id=8, node_id=4, protocol="vless", tag="test", port=port)],
                                          groups=[dict(id=3, name="group", is_disabled=False)],
                                          users_groups_association=[dict(user_id=1, groups_id=3)],
                                          inbounds_groups_association=[dict(inbound_id=8, group_id=3)],
                                          hosts=[dict(id=1, inbound_id=8, priority=1,
                                                      profile=dict(remark="local", addresses=["127.0.0.1"]))],
                                          users=users)))
        migrate = [directory / "didvan-migrate", "pasarguard", "--source", source, "--target", target]

        def launch(args):
            output = subprocess.run(migrate + args, cwd=root, env=env, capture_output=True, timeout=30)
            check(output.returncode == 0 and key not in output.stdout + output.stderr, "migration")
            return json.loads(output.stdout)

        launch(["--confirm", launch([])["confirmation"]])
        sealed = root / "sealed"
        target.rename(sealed)
        shutil.copytree(sealed, target)
        database = target / "didvan.db"
        with sqlite3.connect(database) as db:
            local, paused = db.execute("SELECT id,paused FROM nodes").fetchone()
            check(paused and db.execute("SELECT is_enabled,allow_all_users FROM inbounds").fetchone() == (0, 0),
                  "routes enabled before rehearsal")
            db.execute("UPDATE nodes SET is_local=1,paused=0")
            db.execute("INSERT INTO user_allocations SELECT id,?,0,1 FROM users", (local,))
            db.execute("UPDATE inbounds SET listen='127.0.0.1',is_enabled=1")
            db.execute("INSERT INTO outbounds(id,node_id,tag,protocol,is_default,created_at,updated_at) VALUES(?,?,?,?,1,?,?)",
                       (str(uuid.uuid4()), local, "direct", "direct", users[0]["created_at"], users[0]["created_at"]))
            uid, native = db.execute("SELECT id,sub_token FROM users WHERE username='user1'").fetchone()
            check(uid == original_uuid, "original VLESS credential changed")
        db.close()
        print("PASS original VLESS identity, group and host on isolated activation")

        def encode(data):
            return base64.urlsafe_b64encode(data).rstrip(b"=")

        def signed(user=1, issued=1767312001):
            payload = encode(f"v3,{user},{issued}".encode())
            return (payload + b"." + encode(hmac.digest(key, payload, "sha256"))).decode()

        old = signed()
        path = "/old/feed/" + old
        config = root / "links.json"
        panel, links = address(), address()
        config.write_text(json.dumps(dict(listen=links, key_file=str(keyfile),
                                          bases=["https://old.invalid/old/feed", "https://sub.invalid/sub",
                                                 "https://" + links + "/old/feed"])))
        env.pop("DIDVAN_INIT_USERNAME")
        env.pop("DIDVAN_INIT_PASSWORD")
        env.update(DIDVAN_LISTEN=panel, DIDVAN_LINKS_CONFIG=str(config), DIDVAN_ZURVAN_BIN=str(core or "/nonexistent/zurvan"),
                   DIDVAN_ZURVAN_API="http://" + address(), DIDVAN_ZURVAN_TOKEN=secrets.token_hex(32), RUST_LOG="tower_http=trace,didvan_server=info")
        opener = urllib.request.build_opener(urllib.request.ProxyHandler({}),
                                             urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

        csrf = ""

        def get(addr, route, status, host="old.invalid", data=None, method=None):
            request = urllib.request.Request("http://" + addr + route, method=method,
                                             data=json.dumps(data).encode() if data else None,
                                             headers={"Host": host, "User-Agent": "sing-box",
                                                      "Content-Type": "application/json"})
            if csrf and data:
                request.add_header("X-CSRF-Token", csrf)
            try:
                result = opener.open(request, timeout=10)
            except urllib.error.HTTPError as error:
                result = error
            with result:
                check(result.code == status and result.url == request.full_url, f"expected {status} got {result.code}")
                body = result.read()
                if addr == links or old in route:
                    check(native.encode() not in body and old.encode() not in body, "token in body")
                    if status == 200:
                        check("no-store" in result.headers["cache-control"] and
                              "download=700; total=1000" in result.headers["subscription-userinfo"], "headers")
                return body

        stats = "/api/v1/system/legacy-subscriptions"
        keyfile.write_bytes(secrets.token_hex(32).encode())
        invalid = subprocess.run([directory / "didvan-server"], cwd=target, env=env, capture_output=True, timeout=5)
        check(invalid.returncode != 0 and keyfile.read_bytes() not in invalid.stderr, "wrong signing key")
        keyfile.write_bytes(key)
        print("PASS mismatched signing key refused at startup")
        for phase in range(3):
            if phase:
                with sqlite3.connect(database) as db:
                    db.execute("PRAGMA wal_checkpoint(TRUNCATE)")
                db.close()
                for action in ("snapshot", "restore"):
                    destination = root / (action + str(phase))
                    migrate = [directory / "didvan-migrate", action, "--source", target, "--target", destination]
                    check(launch(["--confirm", launch([])["confirmation"]])["status"] == "verified", action)
                    target = destination
                database = target / "didvan.db"
                print("PASS offline snapshot and restore", phase)
            with (root / "log").open("ab") as log:
                proc = subprocess.Popen([directory / "didvan-server"], cwd=target, env=env, stdout=log, stderr=log)
                try:
                    for _ in range(150):
                        check(proc.poll() is None, "startup")
                        try:
                            get(panel, "/live", 204)
                            break
                        except OSError:
                            time.sleep(0.1)
                    else:
                        raise RuntimeError("startup timeout")
                    if core:
                        port = int(env["DIDVAN_ZURVAN_API"].split(":")[-1])
                        for _ in range(60):
                            try:
                                with socket.create_connection(("127.0.0.1", port), timeout=1):
                                    break
                            except OSError:
                                time.sleep(0.05)
                        else:
                            raise RuntimeError("local core startup")
                    if phase == 0:
                        get(panel, stats, 401)
                        csrf = json.loads(get(panel, "/api/v1/auth/login", 200, data=dict(username="bootstrap", password=password)))["csrf_token"]
                        direct = get(panel, "/sub/" + native, 200)
                        check(get(links, path, 200) == direct, "native parity")
                        check(get(panel, "/sub/" + old, 200, "sub.invalid") == direct, "original path")
                        get(panel, "/sub/" + old + "/", 200, "sub.invalid", method="HEAD")
                        get(panel, "/sub/" + old + "/sing_box", 200, "sub.invalid", method="HEAD")
                        check(get(links, path + "/sing_box", 200) == direct, "format")
                        get(links, path + "/links", 200, method="HEAD")
                        get(links, path + "/links_base64", 200, method="HEAD")
                        get(links, path + "/clash_meta", 200, method="HEAD")
                        get(links, path + "/xray", 406)
                        get(links, path + "/wireguard", 404)
                        get(links, "/sub/" + old + "/", 200, "sub.invalid", method="HEAD")
                        for field, rejected, restored in [("status", "disabled", "active"),
                                                           ("expire_at", "2020-01-01T00:00:00Z", None),
                                                           ("traffic_limit_bytes", 700, 1000)]:
                            db = sqlite3.connect(database, isolation_level=None)
                            try:
                                db.execute(f"UPDATE users SET {field}=? WHERE id=?", (rejected, uid))
                                get(links, path, 404)
                                if field == "status" and core:
                                    get(panel, "/api/v1/users/bulk", 204, data=dict(ids=[uid], action="enable"))
                                else:
                                    db.execute(f"UPDATE users SET {field}=? WHERE id=?", (restored, uid))
                            finally:
                                db.close()
                        with sqlite3.connect(database, isolation_level=None) as db:
                            db.execute("UPDATE inbounds SET protocol='trojan'")
                            get(links, path, 406)
                            db.execute("UPDATE inbounds SET protocol='vless'")
                            db.execute("UPDATE users SET device_limit=1 WHERE id=?", (uid,))
                            get(links, path, 403)
                            db.execute("UPDATE users SET device_limit=0 WHERE id=?", (uid,))
                        db.close()
                        for invalid in [signed(2), signed(3), signed(issued=1767312000), signed(issued=1767398401),
                                        old[:-2] + ("XX" if not old.endswith("XX") else "YY"), native]:
                            get(links, "/old/feed/" + invalid, 404)
                        get(links, path, 404, "wrong.invalid")
                        get(links, path + "/info", 404)
                        get(links, path + "/unexpected", 404)
                        get(links, path, 405, method="POST")
                        get(links, "/sub/" + old, 404)
                        get(links, "/api/v1/users", 404)
                        profile = root / "profile.json"
                        profile.write_bytes(direct)
                        result = subprocess.run(["sing-box", "check", "-c", profile], capture_output=True, timeout=15)
                        check(result.returncode == 0, "sing-box config validation")
                        check(json.loads(get(panel, stats, 200))["downloads"] == 3, "HEAD or denial counted")
                        print("PASS signed URLs, exact host/path, HEAD, native parity, usage, invalid links, sing-box check")
                        with http.server.HTTPServer(("127.0.0.1", 0), AgentProbe) as agent:
                            worker = threading.Thread(target=agent.serve_forever, daemon=True)
                            worker.start()
                            try:
                                verify_guard(directory, root, env, sealed, uid, panel, links, path,
                                             signed(issued=1767312000), agent)
                            finally:
                                agent.shutdown()
                                worker.join()
                    elif phase == 1:
                        refresh = subprocess.run(["sing-box", "tools", "fetch",
                                                  "http://" + links + path + "/sing_box"],
                                                 cwd=root, env=env, capture_output=True, timeout=12)
                        check(refresh.returncode == 0 and refresh.stdout.strip() == direct.strip(), "client subscription refresh")
                        updated = refresh.stdout
                        if core:
                            profile.write_bytes(updated)
                            result = subprocess.run(["sing-box", "tools", "fetch", "-c", profile, "-o", "proxy",
                                                     "http://" + panel + "/live"], capture_output=True, timeout=12)
                            check(result.returncode == 0, "client connectivity after refresh")
                            print("PASS sing-box through refreshed subscription to local Zurvan and loopback HTTP")
                        usage = json.loads(get(panel, stats, 200))
                        check(usage["downloads"] == 5 and usage["users_30d"] == 1, "anonymous usage counters")
                        get(panel, "/api/v1/users/bulk", 204 if core else 502, data=dict(ids=[uid], action="revoke_sub"))
                        get(links, path, 404)
                        get(panel, "/sub/" + old, 404, "sub.invalid")
                        print("PASS revocation", "with local core" if core else "despite unavailable core")
                    else:
                        get(links, path, 404)
                        get(links, "/old/feed/" + signed(2), 404)
                        with sqlite3.connect(database) as db:
                            check(db.execute("SELECT status,traffic_used_bytes,traffic_limit_bytes FROM users WHERE username='user2'").fetchone()
                                  == ("disabled", 700, 1000), "disabled user drift")
                        db.close()
                        usage = json.loads(get(panel, stats, 200))
                        check(usage["remaining"] == 1 and usage["users_30d"] == 0 and usage["downloads"] == 5, "revocation lost")
                        print("PASS restarts, admin usage counters and permanent revocation via panel API")
                finally:
                    proc.terminate()
                    proc.wait(timeout=15)
        logs = (root / "log").read_bytes()
        check(all(value not in logs for value in (old.encode(), native.encode(), key)), "secret logged")
        check(all(value not in database.read_bytes() for value in (old.encode(), key)), "secret stored")
        print("PASS no old token or key stored in database, no tokens or key in HTTP trace")


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve(), Path(sys.argv[2]).resolve() if len(sys.argv) > 2 else None)
