import json
import os
import re
import socket
import socketserver
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path
from urllib.parse import urljoin

import requests

ui_lab = Path(__file__).resolve().with_name("resilience_ui.cjs")
bin_dir, core = [str(Path(arg).resolve()) for arg in sys.argv[1:]]
if socket.if_nameindex() != [(1, "lo")]:
    raise SystemExit(
        "Run in an isolated Linux network namespace with only loopback enabled"
    )
core_token = uuid.uuid4().hex
base = "http://127.0.0.1:8888"
api = base + "/api/v1"
s = requests.Session()
s.trust_env = False
children = []
duration = int(os.getenv("DIDVAN_SOAK_SECONDS", "0"))
remote_soak = os.getenv("DIDVAN_SOAK_EDGE") == "1"
edge_token = uuid.uuid4().hex + uuid.uuid4().hex


class Echo(socketserver.BaseRequestHandler):
    def handle(self):
        while data := self.request.recv(65536):
            self.request.sendall(data)


def start(argv, **kwargs):
    env = dict(PATH=os.environ["PATH"], HOME=os.getcwd(), **kwargs)
    p = subprocess.Popen(argv, env=env, stdout=log, stderr=log)
    children.append(p)
    return p


def wait_for(check, seconds=15):
    until = time.monotonic() + seconds
    while time.monotonic() < until:
        try:
            if check():
                return
        except (requests.RequestException, OSError):
            pass
        time.sleep(0.15)
    raise RuntimeError("timeout waiting for " + str(check))


def call(path, data=None, expected=200, method=None):
    r = s.request(
        method or ("POST" if data is not None else "GET"),
        api + path,
        json=data,
        timeout=10,
    )
    assert r.status_code == expected, (path, r.status_code, r.text[:240])
    return r.json() if r.content else None


def exact(c, n):
    b = bytearray()
    while len(b) < n:
        x = c.recv(n - len(b))
        if not x:
            raise ConnectionResetError()
        b.extend(x)
    return bytes(b)


def connect(uid, port=12345, size=32):
    c = socket.create_connection(("127.0.0.1", port), timeout=2)
    data = os.urandom(size)
    c.sendall(
        bytes([0])
        + uuid.UUID(uid).bytes
        + bytes([0, 1])
        + (18787).to_bytes(2, "big")
        + bytes([1, 127, 0, 0, 1])
        + data
    )
    assert exact(c, 2) == bytes(2)
    assert exact(c, size) == data
    return c


def denied(uid):
    try:
        connect(uid).close()
    except (ConnectionResetError, BrokenPipeError):
        return
    raise AssertionError("revoked user connected")


def closed(c):
    try:
        assert c.recv(1) == b""
    except ConnectionResetError:
        pass
    c.close()


def soak(user, url, token, connect=connect, *, prior_bytes=0):
    uid = user["id"]
    sub = base + "/sub/" + user["sub_token"] + "?format=raw"
    headers = {"Authorization": "Bearer " + token}

    def snapshot():
        r = requests.get(url + "/api/v1/stats/snapshot", headers=headers, timeout=5)
        r.raise_for_status()
        return r.json()

    def fetch_profile(_):
        with requests.get(sub, timeout=5) as response:
            assert response.status_code == 200 and f"vless://{uid}@" in response.text

    def burst(_):
        start = time.monotonic()
        with connect(uid, size=65536):
            return round((time.monotonic() - start) * 1000, 2)

    initial = snapshot()
    ledger = initial["runtime_id"]
    before = sum(row["bytes_up"] + row["bytes_down"] for row in initial["users"]
                 if row["name"].startswith(uid + "/"))
    assert before == prior_bytes, (before, prior_bytes)
    start_time = time.monotonic()
    expected = prior_bytes + 64
    cycle = 0
    with connect(uid) as persistent, ThreadPoolExecutor(max_workers=8) as pool:
        while True:
            data = os.urandom(65536)
            persistent.sendall(data)
            assert exact(persistent, len(data)) == data
            profiles = [pool.submit(fetch_profile, i) for i in range(8)]
            times = sorted(pool.map(burst, range(16)))
            for profile in profiles:
                profile.result()
            expected += 2 * len(data) * 17

            def settled(expected=expected):
                snap = snapshot()
                assert snap["durable"] and snap["runtime_id"] == ledger
                row = next(x for x in snap["users"] if x["name"].startswith(uid + "/"))
                return (
                    row["bytes_up"] + row["bytes_down"] == expected
                    and row["unsettled"] == 0
                )

            wait_for(settled, 5)
            elapsed = time.monotonic() - start_time
            cycle += 1
            print(
                json.dumps(
                    {
                        "timestamp": int(time.time()),
                        "elapsed_s": round(elapsed, 2),
                        "cycles": cycle,
                        "new_sessions": cycle * 16,
                        "profiles": cycle * 8,
                        "verified_bytes": expected,
                        "median_ms": round((times[7] + times[8]) / 2, 2),
                        "max_ms": times[-1],
                    }
                ),
                flush=True,
            )
            if elapsed >= duration:
                print("PASS soak", duration, flush=True)
                return
            time.sleep(min(30, duration - elapsed))


def check_portal(prefix):
    panel = prefix.rstrip("/")
    paths = [
        panel + "/nodes",
        panel + "/nodes/",
        panel + "/groups",
        panel + "/portal/dummy",
        "/sub/dummy",
    ]
    if panel != "/portal":
        paths.append("/portal/dummy")
    for path in dict.fromkeys(paths):
        response = s.get(
            base + path,
            headers={"Accept": "text/html", "User-Agent": "Mozilla/5.0 Chrome/120.0"},
            timeout=5,
        )
        assert response.status_code == 200, path
        root = re.search(r'<base href="([^"]+)"', response.text)
        assert root, path
        public = path == "/sub/dummy" or (
            path == "/portal/dummy" and panel != "/portal"
        )
        expected = "/" if public else panel + "/"
        assert root.group(1) == expected
        if public:
            assert "__DIDVAN_PUBLIC_SUB__=true" in response.text
            assert "__DIDVAN_BASE_PATH__" not in response.text
        resources = re.findall(r'(?:src|href)="([^"]+\.(?:js|css))"', response.text)
        assert any(item.endswith(".js") for item in resources)
        assert any(item.endswith(".css") for item in resources)
        for item in resources:
            target = urljoin(urljoin(response.url, root.group(1)), item)
            assert target.startswith(base + expected + "assets/")
            asset = s.get(target, timeout=5)
            assert asset.status_code == 200
            mime = "javascript" if item.endswith(".js") else "text/css"
            assert mime in asset.headers["Content-Type"], (path, item)
        print("PASS portal", prefix, path)
    assert s.get(base + "/api/v1/public/sub/dummy", timeout=5).status_code == 404
    assert s.get(base + "/sub/dummy?format=raw", timeout=5).status_code == 404
    if panel:
        assert s.get(base + "/nodes", timeout=5).status_code == 404


def weighted(req, ib):
    node = next(n for n in call("/nodes") if n["is_local"])

    def set_rate(kind, target, rate, cap=None, status=204):
        call("/traffic-rates", dict(kind=kind, id=target, rate_pct=rate, raw_limit=cap), status, "PUT")

    set_rate("nodes", node["id"], 150)
    set_rate("inbounds", ib["id"], 50)
    set_rate("inbounds", ib["id"], 1001, status=400)
    second = call("/inbounds", dict(ib, tag="regular", port=12346), 201)
    order = dict(req, operation_id=str(uuid.uuid4()), inbound_ids=[ib["id"], second["id"]])
    uid = call("/users", order, 201)["id"]

    def verify(charged, raw):
        def synced():
            actual = call("/traffic-rates")["raw"][uid]
            user = next(u for u in call("/users") if u["id"] == uid)
            return actual == raw and user["traffic_used_bytes"] == charged
        wait_for(synced, 24)

    connect(uid, size=100).close()
    connect(uid, port=12346, size=50).close()
    verify(250, 300)
    set_rate("users", uid, 0, 500)
    call("/users/" + uid, {"traffic_limit_bytes": 5000001}, method="PUT")
    connect(uid, size=100).close()
    verify(250, 500)
    denied(uid)
    top_up = dict(traffic_limit_bytes=5000002, rate_pct=200, add_raw_bytes=100)
    for _ in range(2):
        call("/users/" + uid + "/rated", top_up, method="PUT")
    assert call("/traffic-rates")["limits"][uid] == 600
    connect(uid, size=50).close()
    verify(450, 600)
    print("PASS mixed node and inbound rates, free cap, prospective subscription override")


def publish(ib, node=None, address=None):
    catalog=call("/hosts")
    profile=dict(remark=ib["tag"],addresses=[address or ib.get("share_host_override") or "127.0.0.1"],node_id=node)
    catalog["hosts"].append(dict(id=str(uuid.uuid4()),inbound_id=ib["id"],profile=profile))
    return call("/hosts",catalog,method="PUT")


def run():
    socketserver.ThreadingTCPServer.request_queue_size = 64
    echo = socketserver.ThreadingTCPServer(("127.0.0.1", 18787), Echo)
    echo.daemon_threads = True
    threading.Thread(target=echo.serve_forever, daemon=True).start()
    password = uuid.uuid4().hex
    master = uuid.uuid4().hex
    panel = start(
        [bin_dir + "/didvan-server"],
        DIDVAN_LISTEN="127.0.0.1:8888",
        DIDVAN_PANEL_PATH=os.getenv("DIDVAN_PORTAL", "/"),
        DIDVAN_INIT_USERNAME="labadmin",
        DIDVAN_INIT_PASSWORD=password,
        DIDVAN_MASTER_KEY=master,
        DIDVAN_ZURVAN_BIN=core,
        DIDVAN_ZURVAN_TOKEN=core_token,
        ZURVAN_LEDGER="local.ledger",
        DIDVAN_LEASE_SECONDS="60" if duration or os.getenv("DIDVAN_FAILOVER") == "1" else "18",
        DIDVAN_EDGE_LEASE_SECONDS=os.getenv("DIDVAN_EDGE_LEASE_SECONDS", "18"),
    )
    wait_for(lambda: s.get("http://127.0.0.1:9090/health", timeout=1).ok)
    wait_for(lambda: s.get(base + "/", timeout=2).status_code < 500)
    if prefix := os.getenv("DIDVAN_PORTAL"):
        return check_portal(prefix)
    login = call("/auth/login", {"username": "labadmin", "password": password})
    s.headers.update({"X-CSRF-Token": login["csrf_token"]})
    ib = call(
        "/inbounds",
        {
            "tag": "test",
            "protocol": "vless",
            "listen": "127.0.0.1",
            "port": 12345,
            "share_host_override": "127.0.0.1",
            "settings_json": "{}",
            "tls_json": "{}",
            "transport_json": "{}",
            "sniff_enabled": False,
            "is_enabled": True,
            "allow_all_users": False,
        },
        201,
    )
    publish(ib,next(n["id"] for n in call("/nodes") if n["is_local"]))
    denied(ib["id"])
    call(
        "/inbounds",
        dict(ib, tag="unsupported", port=12349, tls_json='{"security":"reality"}'),
        400,
    )
    print("PASS reject incomplete REALITY settings")
    req = {
        "username": "labuser",
        "traffic_limit_bytes": 5000001,
        "expire_at": "2035-02-01T04:05:06Z",
        "reset_strategy": "no_reset",
        "ip_limit": 0,
        "inbound_ids": [ib["id"]],
    }
    call("/users", dict(req, inbound_ids=[]), 400)
    if os.getenv("DIDVAN_UI") == "1":
        subprocess.run(["node", str(ui_lab)], env=dict(os.environ, LAB_PASSWORD=password), check=True)
        return
    if os.getenv("DIDVAN_RESILIENCE") == "1":
        import resilience_lab
        return resilience_lab.run(panel,master,password,core_token,bin_dir,core,base,s,call,start,wait_for,req,connect)
    if os.getenv("DIDVAN_FAILOVER") == "1":
        other = call("/inbounds", dict(ib, tag="backup", port=12346), 201)
        publish(other)
        peer = call("/users", dict(req, inbound_ids=[ib["id"], other["id"]]), 201)
        url = base + "/sub/" + peer["sub_token"] + "?format="
        profile = s.get(url + "singbox", timeout=5).json()
        group = next(o for o in profile["outbounds"] if o["type"] == "urltest")
        assert set(group["outbounds"]) == {"test", "backup"}
        clash = s.get(url + "clash", timeout=5).text
        assert "type: fallback" in clash and "DIRECT" not in clash
        native = s.get(url + "zurvan", timeout=5).text
        assert "url-test" in native
        Path("client.toml").write_text(native)
        subprocess.run([core, "check", "-c", "client.toml"], check=True)
        print("PASS multi-route profiles and Zurvan client parser")
        import resilience_lab
        resilience_lab.handoff(panel, call, url, core, start, wait_for, exact)
        return
    if os.getenv("DIDVAN_WEIGHTED") == "1":
        return weighted(req, ib)
    if os.getenv("DIDVAN_ISOLATION") == "1":
        return isolation(req)
    if os.getenv("DIDVAN_RECOVERY") == "1":
        check_ipv6(ib, req)
        return recovery(panel, master, req, password)
    if xray := os.getenv("DIDVAN_XRAY"):
        import reality_lab

        return reality_lab.run(
            xray,
            core,
            panel,
            api,
            base,
            call,
            start,
            exact,
            wait_for,
            req,
            soak,
            core_token,
            bin_dir,
            publish,
        )
    if duration and not remote_soak:
        trial = call("/users", dict(req, traffic_limit_bytes=0), 201)
        return soak(trial, "http://127.0.0.1:9090", core_token)
    order = dict(req, operation_id=str(uuid.uuid4()))

    def submit_order(_):
        result = requests.post(
            api + "/users",
            cookies=s.cookies.copy(),
            headers=dict(s.headers),
            json=order,
            timeout=15,
        )
        assert result.status_code in (200, 201), result.status_code
        return result.status_code, result.json()

    with ThreadPoolExecutor(max_workers=8) as pool:
        results = list(pool.map(submit_order, range(100)))
    assert sum(code == 201 for code, _ in results) == 1
    assert len({(u["id"], u["sub_token"]) for _, u in results}) == 1
    user = results[0][1]
    print("PASS 100 concurrent order attempts grant one account")
    assert call("/users", order)["id"] == user["id"]
    call("/users", dict(order, traffic_limit_bytes=5000003), 409)
    uid = user["id"]
    assert (
        user["traffic_limit_bytes"] == 5000001 and user["expire_at"] == req["expire_at"]
    )
    call("/users", req, 409)
    sub = base + "/sub/" + user["sub_token"]
    assert s.get(sub).ok
    c = connect(uid)
    updated = call(
        "/users/" + uid,
        {"clear_expiry": True, "traffic_limit_bytes": 5000002},
        method="PUT",
    )
    assert updated["traffic_limit_bytes"] == 5000002 and updated["expire_at"] is None
    c.sendall(b"exact")
    assert exact(c, 5) == b"exact"
    print("PASS create, exact limits, duplicate, deny empty roster")
    auth = {"Authorization": "Bearer " + core_token}
    assert s.get("http://127.0.0.1:9090/connections").status_code == 401
    sessions = s.get("http://127.0.0.1:9090/connections", headers=auth).json()[
        "connections"
    ]
    assert s.delete(
        "http://127.0.0.1:9090/connections/" + str(sessions[0]["id"]), headers=auth
    ).json()["killed"]
    closed(c)
    call("/zurvan/restart", {})
    c = connect(uid)
    print("PASS kill and access after restart")
    peer = call("/users", dict(req, username="peer"), 201)
    other = connect(peer["id"])

    def bulk(a):
        call("/users/bulk", {"ids": [uid], "action": a}, 204)

    bulk("disable")
    closed(c)
    denied(uid)
    assert s.get(sub).status_code == 404
    other.sendall(b"alive")
    assert exact(other, 5) == b"alive"
    other.close()
    call("/zurvan/restart", {})
    denied(uid)
    bulk("enable")
    connect(uid).close()
    print("PASS disable immediately, peer live, disabled after restart, enable")
    call("/zurvan/restart", {})
    c = connect(uid)
    bulk("delete")
    call("/users", order, 409)
    closed(c)
    Path("zurvan.toml").write_text("invalid stale configuration")
    call("/zurvan/restart", {})
    denied(uid)
    connect(peer["id"]).close()
    print("PASS deletion survives restart")
    call("/zurvan/stop", {})
    call("/users", req, 502)
    assert all(u["username"] != "labuser" for u in call("/users"))
    print("PASS unavailable core rejected and no phantom record")
    call("/zurvan/start", {})
    remote(req, peer)
    panel.terminate()
    panel.wait(timeout=10)
    restarted = start([bin_dir + "/didvan-server"], DIDVAN_LISTEN="127.0.0.1:8888")
    assert restarted.wait(timeout=5) == 1
    print("PASS panel refuses to reopen pinned database without ledger")


def isolation(req):
    def reseller(name):
        password = uuid.uuid4().hex
        admin = call(
            "/admins", {"username": name, "password": password, "role": "reseller"}, 201
        )
        session = requests.Session()
        session.trust_env = False
        login = session.post(
            api + "/auth/login",
            json={"username": name, "password": password},
            timeout=10,
        )
        login.raise_for_status()
        session.headers.update({"X-CSRF-Token": login.json()["csrf_token"]})
        return session, admin["id"]

    a, admin_id = reseller("branch-a")
    b, _ = reseller("branch-b")
    call(
        "/resellers/quotas",
        {
            "admin_id": admin_id,
            "max_users": 1,
            "max_traffic_gb": 4,
            "credit_balance": 0.0,
        },
        method="PUT",
    )

    def submit(i):
        return requests.post(
            api + "/users",
            json=dict(req, username=f"seat{i}"),
            cookies=a.cookies.copy(),
            headers=dict(a.headers),
            timeout=10,
        )

    with ThreadPoolExecutor(max_workers=2) as pool:
        results = list(pool.map(submit, range(2)))
    assert sorted(r.status_code for r in results) == [201, 403], [
        r.status_code for r in results
    ]
    alice = next(r.json() for r in results if r.status_code == 201)
    bob = b.post(api + "/users", json=dict(req, username="ownerb"), timeout=10)
    assert bob.status_code == 201, bob.status_code
    bob = bob.json()
    print(
        "PASS concurrent reseller purchases allocate the last available seat exactly once"
    )
    target = api + "/users/" + bob["id"]
    assert a.get(target + "/bindings", timeout=3).status_code == 403
    assert (
        a.get(api + "/users/" + alice["id"] + "/bindings", timeout=3).json()
        == req["inbound_ids"]
    )
    assert (
        a.get(
            api + "/subscriptions/" + bob["sub_token"] + "/uris", timeout=3
        ).status_code
        == 403
    )
    assert a.put(target, json={"rotate_token": True}, timeout=3).status_code == 403
    assert a.delete(api + "/subscriptions/" + bob["id"], timeout=3).status_code == 403
    assert (
        a.post(
            api + "/users/bulk",
            json={"ids": [alice["id"], bob["id"]], "action": "disable"},
            timeout=5,
        ).status_code
        == 403
    )
    for user in [alice, bob]:
        connect(user["id"]).close()
    for path in ["/zurvan/stats", "/zurvan/connections", "/config/synthesize"]:
        assert a.get(api + path, timeout=3).status_code == 403
    assert (
        a.get(
            api + "/users", headers={"Authorization": "invalid"}, timeout=3
        ).status_code
        == 401
    )
    assert (
        a.get(
            api + "/users",
            headers={"Authorization": "Bearer invalid", "X-API-Key": "invalid"},
            timeout=3,
        ).status_code
        == 401
    )
    key = call("/system/api-keys", {"name": "audit-reader", "scope": "read_only"}, 201)[
        "raw_token"
    ]
    assert (
        requests.post(
            api + "/auth/logout", headers={"Authorization": "Bearer " + key}, timeout=3
        ).status_code
        == 403
    )
    print(
        "PASS tenant isolation, bulk preflight, read-only key and malformed header rejection"
    )

    def change(i):
        headers = dict(s.headers)
        cookies = s.cookies.copy()
        if i == 2:
            return requests.post(
                api + "/users/bulk",
                json={"ids": [bob["id"]], "action": "disable"},
                headers=headers,
                cookies=cookies,
                timeout=12,
            ).status_code
        return requests.put(
            target,
            json={"expire_at": "2036-02-01T04:05:06Z"},
            headers=headers,
            cookies=cookies,
            timeout=12,
        ).status_code

    with ThreadPoolExecutor(max_workers=4) as pool:
        codes = list(pool.map(change, range(4)))
    assert codes == [200, 200, 204, 200], codes
    denied(bob["id"])
    assert s.get(base + "/sub/" + bob["sub_token"], timeout=3).status_code == 404
    call("/zurvan/restart", {})
    denied(bob["id"])
    connect(alice["id"]).close()
    print("PASS concurrent expiry updates do not undo revocation after restart")
    a.close()
    b.close()


def check_ipv6(ib, req):
    from urllib.parse import urlsplit

    class V6(socketserver.ThreadingTCPServer):
        address_family = socket.AF_INET6
        daemon_threads = True

    with V6(("::1", 18788), Echo) as echo6:
        threading.Thread(target=echo6.serve_forever, daemon=True).start()
        ib6 = call(
            "/inbounds",
            dict(
                ib,
                tag="v6",
                listen="::1",
                port=12346,
                share_address_strategy="custom",
                share_host_override="::1",
            ),
            201,
        )
        publish(ib6)
        u = call("/users", dict(req, username="v6user", inbound_ids=[ib6["id"]]), 201)
        uid = u["id"]
        sub = base + "/sub/" + u["sub_token"]
        raw = s.get(sub + "?format=raw", timeout=3).text.strip()
        for addr, kind, port in (("::1", 3, 18788), ("127.0.0.1", 1, 18787)):
            with socket.create_connection(("::1", 12346), timeout=4) as c:
                payload = os.urandom(65536)
                c.sendall(
                    bytes([0])
                    + uuid.UUID(uid).bytes
                    + bytes([0, 1])
                    + port.to_bytes(2, "big")
                    + bytes([kind])
                    + socket.inet_pton(
                        socket.AF_INET6 if kind == 3 else socket.AF_INET, addr
                    )
                    + payload
                )
                assert exact(c, 2) == bytes(2)
                assert exact(c, len(payload)) == payload
                print("PASS IPv6 inbound to", addr, "65536 bytes")
        sb = s.get(sub + "?format=singbox", timeout=3).json()
        assert [o["server"] for o in sb["outbounds"] if o["type"] == "vless"] == ["::1"]
        print("PASS IPv6 sing-box server")
        assert "@[::1]:12346?" in raw and urlsplit(raw).hostname == "::1"
        print("PASS IPv6 raw URI")


def recovery(panel, master, req, password):
    import shutil
    import sqlite3

    with tempfile.TemporaryDirectory() as backup:
        order = dict(req, operation_id=str(uuid.uuid4()))
        user = call("/users", order, 201)
        uid = user["id"]
        sub = base + "/sub/" + user["sub_token"] + "?format=raw"

        def valid(url):
            result = s.get(url, timeout=3)
            return result.ok and uid in result.text

        assert valid(sub)
        rotated = call("/users/" + uid, {"rotate_token": True}, method="PUT")
        assert rotated["id"] == uid
        new_url = base + "/sub/" + rotated["sub_token"] + "?format=raw"
        assert valid(new_url) and s.get(sub, timeout=3).status_code == 404
        print("PASS token rotation invalidates old link and retains service ID")
        headers = {"Authorization": "Bearer " + core_token}

        def ledger():
            snapshot = s.get(
                "http://127.0.0.1:9090/api/v1/stats/snapshot",
                headers=headers,
                timeout=2,
            ).json()
            row = next(x for x in snapshot["users"] if x["name"].startswith(uid + "/"))
            return (
                snapshot["runtime_id"],
                row["bytes_up"] + row["bytes_down"],
                row["unsettled"],
            )

        connect(uid, size=65536).close()
        wait_for(lambda: ledger()[1:] == (131072, 0))
        state = ledger()
        revoked = call("/users", dict(req, username="dropuser"), 201)
        backup_export = call("/system/backups", {}, 201)
        with (
            sqlite3.connect("file:didvan.db?mode=ro", uri=True) as db,
            sqlite3.connect(str(Path(backup) / "old.db")) as dest,
        ):
            db.backup(dest)
        stale = connect(revoked["id"])
        call("/users/bulk", {"ids": [revoked["id"]], "action": "delete"}, 204)
        closed(stale)
        denied(revoked["id"])
        call(
            "/system/backups/restore",
            {"encrypted_payload": backup_export["encrypted_payload"]},
            409,
        )
        assert not any(u["username"] == "dropuser" for u in call("/users"))
        print("PASS managed controller refuses stale partial import")
        call("/zurvan/stop", {})
        panel.terminate()
        assert panel.wait(timeout=12) == 0
        for name in ("didvan.db", "local.ledger"):
            assert Path(name).is_file()
            with (
                sqlite3.connect("file:" + name + "?mode=ro", uri=True) as db,
                sqlite3.connect(str(Path(backup) / name)) as dest,
            ):
                db.backup(dest)
                assert dest.execute("PRAGMA integrity_check").fetchone()[0] == "ok"
        with sqlite3.connect(str(Path(backup) / "local.ledger")) as db:
            last_lease = db.execute("SELECT value FROM identity WHERE id=2").fetchone()[
                0
            ]
        shutil.copy2("zurvan.toml", backup)
        with tempfile.TemporaryDirectory() as restored:
            start_time = time.monotonic()
            shutil.copytree(backup, restored, dirs_exist_ok=True)
            os.chdir(restored)
            try:
                second = start(
                    [bin_dir + "/didvan-server"],
                    DIDVAN_LISTEN="127.0.0.1:8888",
                    DIDVAN_MASTER_KEY=master,
                    DIDVAN_ZURVAN_BIN=core,
                    DIDVAN_ZURVAN_TOKEN=core_token,
                    ZURVAN_LEDGER="local.ledger",
                )
                wait_for(lambda: valid(new_url))
                assert s.get(sub, timeout=3).status_code == 404
                denied(revoked["id"])
                assert ledger() == state
                connect(uid).close()
                wait_for(lambda: ledger()[1:] == (131136, 0))
                print(
                    "PASS consistent SQLite recovery with deleted user denied, token rotation retained and exact usage, recovery_s",
                    round(time.monotonic() - start_time, 3),
                )
                s.cookies.clear()
                login = call(
                    "/auth/login", {"username": "labadmin", "password": password}
                )
                s.headers.update({"X-CSRF-Token": login["csrf_token"]})
                assert call("/users", order)["id"] == uid
                assert (
                    len([u for u in call("/users") if u["username"] == "labuser"]) == 1
                )
                print("PASS order idempotency survives backup and restore")
                second.terminate()
                assert second.wait(timeout=12) == 0
            finally:
                os.chdir(work)

        with tempfile.TemporaryDirectory() as old:
            shutil.copytree(backup, old, dirs_exist_ok=True)
            shutil.copy2(Path(backup) / "old.db", Path(old) / "didvan.db")
            os.chdir(old)
            try:
                stale_panel = start(
                    [bin_dir + "/didvan-server"],
                    DIDVAN_LISTEN="127.0.0.1:8888",
                    DIDVAN_MASTER_KEY=master,
                    DIDVAN_ZURVAN_BIN=core,
                    DIDVAN_ZURVAN_TOKEN=core_token,
                    ZURVAN_LEDGER="local.ledger",
                )

                def snapshot():
                    return s.get(
                        "http://127.0.0.1:9090/api/v1/stats/snapshot",
                        headers=headers,
                        timeout=2,
                    ).json()

                wait_for(lambda: snapshot()["durable"])
                wait_for(lambda: s.get(base + "/", timeout=3).ok)
                initial = snapshot()["applied_lease"]
                assert initial == last_lease
                assert not valid(new_url)
                for _ in range(12):
                    denied(revoked["id"])
                    time.sleep(1)
                assert snapshot()["applied_lease"] == initial and not valid(new_url)
                assert stale_panel.poll() is None
                print(
                    "PASS pre-revocation controller backup cannot renew against newer ledger"
                )
                stale_panel.terminate()
                assert stale_panel.wait(timeout=12) == 0
            finally:
                os.chdir(work)


def remote(req, local_only):
    node = "edgeA"
    edge_node = call(
        "/nodes",
        {
            "name": node,
            "address": "192.0.2.1",
            "api_port": 9090,
            "tags": [],
            "country_code": "ZZ",
            "lat": 0,
            "lon": 0,
        },
        201,
    )
    edge_id = edge_node["id"]
    key = call(
        "/system/api-keys", {"name": "edge:" + edge_id, "scope": "read_only"}, 201
    )["raw_token"]
    edge_headers = {"Authorization": "Bearer " + key}
    assert requests.get(api + "/users", headers=edge_headers).status_code == 403
    call("/nodes/" + edge_id + "/inbounds", req["inbound_ids"], 204, "PUT")
    local = next(n["id"] for n in call("/nodes") if n["is_local"])
    publish(next(i for i in call("/inbounds") if i["id"]==req["inbound_ids"][0]),edge_id,"192.0.2.1")
    peer = call(
        "/users", dict(req, username="edgepeer", node_ids=[local, edge_id]), 201
    )
    survivor = call(
        "/users",
        dict(req, username="survivor", node_ids=[edge_id], traffic_limit_bytes=0),
        201,
    )
    denied(survivor["id"])
    capped = call(
        "/users",
        dict(
            req, username="capped", node_ids=[local, edge_id], traffic_limit_bytes=128
        ),
        201,
    )
    connect(capped["id"]).close()
    denied(capped["id"])
    call("/zurvan/stop", {})
    Path("edge.toml").write_text(
        f'[api]\nsecret="{edge_token}"\nrest_listen="127.0.0.1:19090"\n[[outbounds]]\ntag="direct"\ntype="direct"\n[route]\nfinal="direct"\n'
    )
    edge = "http://127.0.0.1:19090"

    def edge_start():
        proc = start([core, "run", "-c", "edge.toml"], ZURVAN_LEDGER="edge.ledger", ZURVAN_OFFLINE_MAX_SECS="900")
        wait_for(lambda: s.get(edge + "/health", timeout=1).ok)
        return proc

    proc = edge_start()
    link = edge + "/api/v1/stats/snapshot"

    def edge_snapshot():
        return requests.get(
            link, headers={"Authorization": "Bearer " + edge_token}, timeout=5
        )

    ledger = edge_snapshot().json()["runtime_id"]
    doc = requests.get(
        api + "/agent/sync",
        params={
            "ledger": ledger,
            "previous_lease": edge_snapshot().json()["applied_lease"],
        },
        headers=edge_headers,
    ).json()
    assert local_only["id"] not in doc["config_toml"]
    assert doc["grants"]["capped"]["limit"] == 64

    def profiles(user):
        response = s.get(
            base + "/sub/" + user["sub_token"] + "?format=singbox", timeout=5
        )
        if response.status_code == 503:
            assert response.headers["Retry-After"] == "15"
            return []
        response.raise_for_status()
        profile = response.json()
        return [o["server"] for o in profile["outbounds"] if o["type"] == "vless"]

    def reject_ack(lease):
        response = requests.post(
            api + "/agent/heartbeat",
            headers=edge_headers,
            timeout=5,
            json={
                "node_name": node,
                "active_connections": 0,
                "cpu_percent": 0,
                "memory_used_bytes": 0,
                "applied_lease": lease,
            },
        )
        assert response.status_code == 409, response.status_code

    reject_ack(None)
    reject_ack(str(uuid.uuid4()))
    assert not profiles(peer)
    print("PASS scoped credential and filtered roster")

    def usage():
        return next(
            x["traffic_used_bytes"] for x in call("/users") if x["id"] == peer["id"]
        )

    baseline = usage()
    agent = start(
        [bin_dir + "/didvan-agent"],
        DIDVAN_CONTROLLER_URL="http://127.0.0.1:1," + base,
        DIDVAN_NODE_NAME=node,
        DIDVAN_API_KEY=key,
        DIDVAN_ZURVAN_API_URL=edge,
        DIDVAN_ZURVAN_TOKEN=edge_token,
        DIDVAN_ZURVAN_CONFIG="edge.toml",
        DIDVAN_HEARTBEAT_SECS="5",
    )
    wait_for(
        lambda: (
            next(n for n in call("/nodes") if n["name"] == node)["status"] == "online"
        )
    )
    reject_ack(doc["lease_id"])
    assert profiles(peer) == ["192.0.2.1"]
    print("PASS fleet profiles")
    wait_for(lambda: "edgepeer" in Path("edge.toml").read_text())
    denied(local_only["id"])
    connect(capped["id"]).close()
    denied(capped["id"])
    print("PASS hard ceiling across two nodes")
    c = connect(peer["id"], size=65536)

    def peer_bytes():
        v = next(
            x
            for x in edge_snapshot().json()["users"]
            if x["name"].startswith(peer["id"])
        )
        return v["bytes_up"] + v["bytes_down"]

    wait_for(lambda: peer_bytes() == 131072)
    agent.send_signal(19)
    proc.kill()
    proc.wait()
    c.close()
    assert "require_ledger = true" in Path("edge.toml").read_text()
    unmetered = start([core, "run", "-c", "edge.toml"])
    assert unmetered.wait(timeout=5) != 0
    print("PASS core rejects managed config without ledger")
    proc = edge_start()
    assert peer_bytes() == 131072 and edge_snapshot().json()["runtime_id"] == ledger
    connect(survivor["id"]).close()
    denied(capped["id"])
    agent.send_signal(18)
    print("PASS offline restart retains prior ceiling")
    wait_for(lambda: usage() == baseline + 131072, 25)
    print("PASS crash recovery and remote usage")
    snapshot = edge_snapshot().json()
    stale_snapshot = dict(
        snapshot,
        users=[dict(item, bytes_up=0, bytes_down=0) for item in snapshot["users"]],
    )
    for event in (stale_snapshot, snapshot, stale_snapshot):
        assert (
            requests.post(
                api + "/agent/traffic/snapshot",
                headers=edge_headers,
                json={"node_name": node, "snapshot": event},
                timeout=5,
            ).status_code
            == 204
        )
    assert usage() == baseline + 131072
    print("PASS reversed reports cannot roll usage back")
    report = {"node_name": node, "snapshot": snapshot}
    for _ in range(2):
        assert (
            requests.post(
                api + "/agent/traffic/snapshot", headers=edge_headers, json=report
            ).status_code
            == 204
        )
    assert usage() == baseline + 131072
    print("PASS retries counted once")
    time.sleep(0.5)
    if duration and remote_soak:
        return soak(survivor, edge, edge_token, prior_bytes=64)
    watcher = connect(survivor["id"])
    held = connect(peer["id"])
    call("/users/bulk", {"ids": [peer["id"]], "action": "disable"}, 502)
    wait_for(lambda: peer["username"] not in Path("edge.toml").read_text())
    closed(held)
    watcher.sendall(b"still open")
    assert exact(watcher, 10) == b"still open"
    watcher.close()
    assert "127.0.0.1:19090" in Path("edge.toml").read_text()
    denied(peer["id"])
    print("PASS remote revocation while local core is stopped, peer stays up")
    if os.getenv("DIDVAN_EDGE_LEASE_SECONDS") == "900":
        agent.terminate()
        agent.wait(timeout=10)
        time.sleep(20)
        assert not profiles(survivor)
        connect(survivor["id"]).close()
        denied(capped["id"])
        print("PASS offline authorization outlives discovery without resetting quota")
        return
    zombie = connect(survivor["id"])
    agent.kill()
    agent.wait()
    zombie.settimeout(21)
    closed(zombie)
    denied(survivor["id"])
    wait_for(lambda: not profiles(survivor))
    print("PASS expired lease closes established sessions and blocks new sessions")
    proc.terminate()
    proc.wait(timeout=10)
    launcher = Path(__file__).resolve().parents[1] / "deploy/edge/edge.sh"
    os.environ["PATH"] = bin_dir + ":" + str(Path(core).parent) + ":" + os.environ["PATH"]
    Path("edge.toml").unlink()
    package = start(
        [str(launcher)],
        DIDVAN_CONTROLLER_URL=base,
        DIDVAN_NODE_NAME=node,
        DIDVAN_API_KEY=key,
        DIDVAN_ZURVAN_TOKEN=edge_token,
        DIDVAN_HEARTBEAT_SECS="5",
        DIDVAN_EDGE_READINESS="1",
        DIDVAN_EDGE_PORT="12345",
        ZURVAN_OFFLINE_MAX_SECS="900",
    )
    try:
        wait_for(lambda: s.get(edge + "/health", timeout=2).status_code == 200, 20)
        connect(survivor["id"]).close()
        denied(capped["id"])
        print("PASS edge launcher requires confirmed policy and keeps the ledger")
    finally:
        package.terminate()
        package.wait(timeout=10)



with tempfile.TemporaryDirectory() as work:
    os.chdir(work)
    with open("test.log", "w+") as log:
        try:
            run()
        except BaseException:
            log.seek(0)
            print(log.read()[-1050:])
            raise
        finally:
            for p in reversed(children):
                p.terminate()
                try:
                    p.wait(timeout=4)
                except subprocess.TimeoutExpired:
                    p.kill()
                    p.wait()
