import copy
import hashlib
import json
import os
from pathlib import Path
import signal
import sys
import threading
import uuid
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

import requests

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ops"))
import probe_routes


class Echo(BaseHTTPRequestHandler):
    def do_POST(self):
        blob = self.rfile.read(int(self.headers["Content-Length"]))
        self.send_response(200)
        self.send_header("Content-Length", str(len(blob)))
        self.end_headers()
        self.wfile.write(blob)

    def log_message(self, *args):
        pass


def run(
    panel,
    master,
    password,
    core_token,
    bin_dir,
    core,
    base,
    s,
    call,
    start,
    wait_for,
    req,
    connect,
):
    uid = call("/users", dict(req, traffic_limit_bytes=50000000), 201)
    other = call("/users", dict(req, username="regular"), 201)
    key = uuid.uuid4().hex + uuid.uuid4().hex
    panel.terminate()
    assert panel.wait(timeout=12) == 0
    start(
        [bin_dir + "/didvan-server"],
        DIDVAN_LISTEN="127.0.0.1:8888",
        DIDVAN_MASTER_KEY=master,
        DIDVAN_ZURVAN_BIN=core,
        DIDVAN_ZURVAN_TOKEN=core_token,
        ZURVAN_LEDGER="local.ledger",
        DIDVAN_LEASE_SECONDS="60",
        DIDVAN_REQUIRE_RECOVERY_PROBE="1",
        DIDVAN_PROBES=json.dumps(
            [
                dict(
                    network="lab",
                    user=uid["id"],
                    key_hash=hashlib.sha256(key.encode()).hexdigest(),
                )
            ]
        ),
    )
    wait_for(lambda: s.get(base + "/live", timeout=1).ok)
    login = call("/auth/login", dict(username="labadmin", password=password))
    s.headers.update({"X-CSRF-Token": login["csrf_token"]})

    def raw(user):
        return requests.get(
            base + "/sub/" + user["sub_token"] + "?format=raw", timeout=3
        ).text

    wait_for(lambda: uid["id"] in raw(uid))
    stable = call("/hosts")
    control = raw(other)
    candidate = copy.deepcopy(stable)
    candidate["hosts"][0]["profile"]["port"] = 19994
    draft = dict(catalog=candidate, users=[uid["id"]])
    review = call(
        "/hosts/review",
        dict(catalog=dict(version=stable["version"], hosts=[]), users=[uid["id"]]),
    )
    assert review["removed"] == 2
    assert not any(fmt["count"] for fmt in review["formats"])
    bot = call("/system/api-keys", dict(name="sales", scope="provisioning"), 201)[
        "raw_token"
    ]
    resp = requests.post(
        base + "/api/v1/users",
        json=dict(req, username="neworder"),
        headers={"Authorization": "Bearer " + bot},
        timeout=5,
    )
    assert resp.status_code == 409, resp.status_code
    assert len(call("/users")) == 2
    print("PASS impact count and insufficient independent provisioning rejected")
    rollout = call("/hosts/stage", draft)
    assert ":19994" in raw(uid) and raw(other) == control
    call("/hosts/stage", draft, 409)
    call("/hosts", stable, 409, "PUT")
    call("/hosts/stage", dict(id=str(uuid.uuid4()), promote=True), 409, "PUT")
    assert call("/traffic/resilience")["stage"]["id"] == rollout["id"]
    print("PASS pilot isolation, stale approval and concurrent draft rejection")
    servers = []
    for address in ("127.0.0.1", "127.0.0.2"):
        server = ThreadingHTTPServer((address, 0), Echo)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        servers.append(server)
    os.environ.update(
        DIDVAN_PANEL=base,
        DIDVAN_PROBE_KEY=key,
        ZURVAN_BIN=core,
        DIDVAN_ECHO_URLS=",".join(
            f"http://{h}:{p}/echo" for h, p in [srv.server_address for srv in servers]
        ),
    )
    endpoint = base + "/api/v1/probe/routes"
    assert requests.get(endpoint, timeout=3).status_code == 401
    for _ in range(5):
        rows = probe_routes.run()
        assert len(rows) == 2 and rows[0]["targets"] == 2 and rows[1]["targets"] == 0, (
            rows
        )
    results = call("/traffic/resilience")
    assert results["stage"] is None and ":12345" in raw(uid) and raw(other) == control
    assert sorted(row["week"] for row in results["rows"]) == [0, 100]
    assert all(row["n"] == 5 for row in results["rows"])
    print(
        "PASS live probe through VLESS, two 64 KiB echoes, network rollups and automatic rollback"
    )
    headers = {"Authorization": "Bearer " + key}
    plan = requests.get(endpoint, headers=headers, timeout=3).json()
    item = plan["items"][0]
    batch = dict(
        run=plan["run"],
        items=[
            dict(
                host=item["host"],
                revision=item["revision"],
                targets=0,
                failure="timeout",
            )
        ],
    )
    assert (
        requests.post(endpoint, headers=headers, json=batch, timeout=4).status_code
        == 200
    )
    assert (
        requests.post(endpoint, headers=headers, json=batch, timeout=4).status_code
        == 409
    )
    probe_routes.run()
    row = next(r for r in call("/traffic/resilience")["rows"] if r["revision"]==f"v{stable['version']}")
    assert row["drops"] == 1 and row["recovery"] is not None, row
    print("PASS single-use report and recovery aggregation")
    candidate["hosts"][0]["profile"].update(port=12345, remark="pilot")
    pilot = call("/hosts/stage", draft)
    call("/hosts/stage", dict(id=pilot["id"], promote=True), 200, "PUT")
    assert "#pilot" in raw(other)
    print("PASS promotion")
    status = call("/zurvan/status")
    os.kill(status["pid"], signal.SIGKILL)
    wait_for(
        lambda: call("/zurvan/status")["restart_count"] > status["restart_count"], 20
    )
    wait_for(lambda: call("/traffic/resilience")["recovering"])
    assert uid["id"] not in raw(uid)
    wait_for(lambda: requests.get(endpoint, headers=headers, timeout=3).ok)
    assert probe_routes.run()[0]["targets"] == 2
    assert not call("/traffic/resilience")["recovering"]
    wait_for(lambda: uid["id"] in raw(uid))
    connect(uid["id"]).close()
    call("/zurvan/stop", {})
    import time

    time.sleep(4)
    assert call("/zurvan/status")["supervisor_state"] == "stopped"
    print("PASS crash recovery and intentional stop")
    for server in servers:
        server.shutdown()
        server.server_close()


def handoff(panel, call, url, core, start, wait_for, exact):
    import select
    import socket
    import socketserver
    import time
    from urllib.parse import urlsplit

    class Gate(socketserver.BaseRequestHandler):
        def handle(self):
            if self.server.blocked:
                return
            with socket.create_connection(("127.0.0.1", self.server.upstream), timeout=3) as dest:
                while True:
                    readable, _, _ = select.select([self.request, dest], [], [], 3)
                    if not readable:
                        return
                    for src in readable:
                        data = src.recv(65536)
                        if not data:
                            return
                        (dest if src == self.request else self.request).sendall(data)

    catalog = call("/hosts")
    gates = []
    for host in catalog["hosts"]:
        gate = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Gate)
        gate.daemon_threads = True
        gate.blocked = False
        gate.upstream = 12345 if host["profile"]["remark"] == "test" else 12346
        threading.Thread(target=gate.serve_forever, daemon=True).start()
        host["profile"]["port"] = gate.server_address[1]
        gates.append(gate)
    call("/hosts", catalog, method="PUT")
    links = requests.get(url + "raw", timeout=4).text.splitlines()
    assert len(links) == 2
    for port, gate in enumerate(gates, 18080):
        uri = next(u for u in links if urlsplit(u).port == gate.server_address[1])
        start([core, "run", "--uri", uri, "--listen", f"127.0.0.1:{port}"])

    def exchange(port):
        with socket.create_connection(("127.0.0.1", port), timeout=2) as client:
            client.sendall(bytes([5, 1, 0]))
            assert exact(client, 2) == bytes([5, 0])
            client.sendall(bytes([5, 1, 0, 1, 127, 0, 0, 1]) + (18787).to_bytes(2, "big"))
            if exact(client, 4) != bytes([5, 0, 0, 1]):
                return False
            exact(client, 6)
            data = os.urandom(256)
            client.sendall(data)
            return exact(client, len(data)) == data

    def blocked(port):
        try:
            assert not exchange(port), "Direct leak or gate bypass"
        except OSError:
            pass

    for port in (18080, 18081):
        wait_for(lambda: exchange(port))
    timings = []
    os.kill(panel.pid, signal.SIGSTOP)
    try:
        for _ in range(50):
            gates[0].blocked = False
            assert exchange(18080)
            gates[0].blocked = True
            blocked(18080)
            before = time.monotonic()
            assert exchange(18081)
            timings.append((time.monotonic() - before) * 1000)
        gates[1].blocked = True
        blocked(18080)
        blocked(18081)
    finally:
        os.kill(panel.pid, signal.SIGCONT)
        for gate in gates:
            gate.shutdown()
            gate.server_close()
    p95 = sorted(timings)[47]
    assert p95 < 30000
    print(f"PASS local saved URI switch with paused controller 50/50, p95 {p95:.2f} ms, both blocked without direct escape")
