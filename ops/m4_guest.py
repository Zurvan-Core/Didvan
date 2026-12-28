import fcntl
import hashlib
import http.client
import http.cookiejar
import http.server
import json
import os
import re
import secrets
import shutil
import socket
import socketserver
import sqlite3
import ssl
import subprocess
import threading
import time
import traceback
import urllib.error
import urllib.request
import uuid
from concurrent.futures import ThreadPoolExecutor
from contextlib import closing
from datetime import datetime
from pathlib import Path


def command(*args):
    subprocess.run(args, check=True)


def boot():
    os.environ.update(PATH="/usr/bin", HOME="/data", LANG="C", TMPDIR="/tmp")
    os.umask(0o077)
    for fs, path in (("devtmpfs", "/dev"), ("proc", "/proc"), ("sysfs", "/sys")):
        command("mount", "-t", fs, fs, path)
    for i in range(3):
        os.dup2(os.open("/dev/console", os.O_RDWR), i)
    for module in sorted(Path("/").glob("module*.ko")):
        command("insmod", module)
    for _ in range(40):
        if Path("/dev/vda").exists() and len(list(Path("/sys/class/net").iterdir())) == 2:
            break
        time.sleep(0.1)
    command("mount", "/dev/vda", "/data")
    if set(os.listdir("/data")) != {"lost+found"}:
        raise RuntimeError("expected blank volume")
    os.chdir("/data")
    for tag in ("io", "journal"):
        if tag == "journal" and Path("/io/role").read_text() not in ("origin", "vault", "recovery"):
            continue
        command(
            "mount", "-t", "9p", "-o", "trans=virtio,version=9p2000.L,cache=none", tag, "/" + tag
        )
    command("ip", "link", "set", "lo", "up")
    interface = next(x.name for x in Path("/sys/class/net").iterdir() if x.name != "lo")
    command("ip", "addr", "add", Path("/io/address").read_text() + "/24", "dev", interface)
    command("ip", "link", "set", interface, "up")
    Path("/io/boot").write_text(Path("/proc/sys/kernel/random/boot_id").read_text())
    print("BOOT", Path("/io/role").read_text(), flush=True)


io = Path("/io")
live = Path("/data/live")
edges = ("edge1", "edge2")
local = "https://127.0.0.1:8443"
remote = "https://10.77.0.11:7443"
backup = "http://127.0.0.1:7001/api"
amount = 8192
workers = 8
load_size = amount


def check(ok, step):
    if not ok:
        raise RuntimeError(step)


def emit(name, data=True):
    path = io / name
    tmp = path.with_suffix(".tmp")
    tmp.write_text(json.dumps(data))
    tmp.replace(path)


def wait(test, step, limit=60):
    deadline = time.monotonic() + limit
    last = None
    while time.monotonic() < deadline:
        try:
            if value := test():
                return value
        except (ConnectionError, urllib.error.URLError, FileNotFoundError) as err:
            last = err
        time.sleep(0.15)
    raise RuntimeError(step) from last


def take(name):
    return wait(lambda: json.loads((io / name).read_text()), name, 720)


def start(name, *args, cwd=live, **more):
    with (io / (name + ".log")).open("ab") as log:
        return subprocess.Popen(
            ["/data/" + name, *args], env=dict(os.environ, **more), cwd=cwd, stdout=log, stderr=log
        )


def stop(p):
    check(p.poll() is None, "service exited")
    p.terminate()
    p.wait(15)


def request(url, data=None, method=None, status=200, token=None):
    headers = {"Content-Type": "application/json"}
    if token:
        headers["Authorization"] = "Bearer " + token
    elif csrf and data is not None:
        headers["X-CSRF-Token"] = csrf
    req = urllib.request.Request(
        url, None if data is None else json.dumps(data).encode(), headers, method=method
    )
    try:
        response = client.open(req, timeout=30)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        body = response.read()
        if response.status != status:
            path = req.selector if "/sub/" not in url else "/sub"
            if req.selector.endswith("/restore"):
                print("Restore error", json.loads(body).get("error"), flush=True)
            raise RuntimeError(f"{path} expected {status}, got {response.status}")
        if body and "application/json" in response.headers.get("Content-Type", ""):
            return json.loads(body)
        return body


def api(path, *args, **kwargs):
    return request(local + "/api/v1/" + path, *args, **kwargs)


def controller(first):
    global csrf
    csrf = None
    password = (io / "password").read_text()
    init = {"DIDVAN_INIT_USERNAME": "labadmin", "DIDVAN_INIT_PASSWORD": password} if first else {}
    p = start(
        "didvan-server",
        DIDVAN_LISTEN="0.0.0.0:8443",
        DIDVAN_ZURVAN_BIN="/data/zurvan",
        DIDVAN_ZURVAN_TOKEN=core_key,
        ZURVAN_LEDGER="local.ledger",
        DIDVAN_TLS_CERT="/io/cert.pem",
        DIDVAN_TLS_KEY="/io/key.pem",
        DIDVAN_LEASE_SECONDS=(io / "lease").read_text(),
        DIDVAN_EDGE_LEASE_SECONDS=(io / "lease").read_text(),
        **init,
    )
    wait(lambda: request(local + "/live", status=204) or True, "controller", 15)
    wait(lambda: request("http://127.0.0.1:9090/health") or True, "local core", 15)
    csrf = api("auth/login", {"username": "labadmin", "password": password})["csrf_token"]
    return p


def provision():
    inbound = api(
        "inbounds",
        {
            "tag": "lab",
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
        status=201,
    )["id"]
    ids, keys = [], {}
    for i, name in enumerate(edges):
        address = f"10.77.0.{12 + i}"
        node = api(
            "nodes",
            {
                "name": name,
                "address": address,
                "api_port": 9090,
                "tags": [],
                "country_code": "ZZ",
                "lat": 0,
                "lon": 0,
            },
            status=201,
        )["id"]
        ids.append(node)
        keys[name] = api(
            "system/api-keys", {"name": "edge:" + node, "scope": "read_only"}, status=201
        )["raw_token"]
        api(f"nodes/{node}/inbounds", [inbound], method="PUT", status=204)
        hosts = api("hosts")
        hosts["hosts"].append(
            {
                "id": str(uuid.uuid4()),
                "inbound_id": inbound,
                "profile": {"remark": name, "addresses": [address], "node_id": node},
            }
        )
        api("hosts", hosts, method="PUT")
    users = {}
    for name in ("survivor", "revoked"):
        record = api(
            "users",
            {
                "username": name,
                "traffic_limit_bytes": 12 * 1024**3
                if (io / "soak_minutes").exists()
                else 500000001,
                "reset_strategy": "no_reset",
                "ip_limit": 0,
                "inbound_ids": [inbound],
                "node_ids": ids,
            },
            status=201,
        )
        users[name] = {k: record[k] for k in ("id", "sub_token")}
    emit("provisioned", {"users": users, "keys": keys})
    return users


class Echo(socketserver.BaseRequestHandler):
    def handle(self):
        while data := self.request.recv(65536):
            self.request.sendall(data)


def probe(uid, size=amount):
    payload = os.urandom(size)
    with socket.create_connection(("127.0.0.1", 12345), timeout=12) as sock:
        sock.sendall(
            bytes([0])
            + uuid.UUID(uid).bytes
            + bytes([0, 1])
            + (18787).to_bytes(2, "big")
            + bytes([1, 127, 0, 0, 1])
            + payload
        )
        with sock.makefile("rb") as stream:
            if stream.read(2) != bytes(2):
                raise ConnectionResetError()
            check(stream.read(size) == payload, "echo mismatch")


def ledger_state(path):
    with closing(sqlite3.connect(path.as_uri() + "?mode=ro", uri=True)) as db:
        return hashlib.sha256("\n".join(db.iterdump()).encode()).hexdigest()


def ledger(path):
    with closing(sqlite3.connect(path)) as db:
        return db.execute("SELECT value FROM identity WHERE id=1").fetchone()[0]


def ledger_service(identity, path):
    config = {
        "ledger_id": identity,
        "ledger_file": str(path),
        "allow_activation": True,
        "incoming": "/data/incoming",
        "listen": (io / "address").read_text() + ":7444",
        "cert_file": "/io/cert.pem",
        "key_file": "/io/key.pem",
        "ca_file": "/io/ca.pem",
        "reader_cert": "/io/origin.pem",
        "writer_cert": "/io/recovery.pem",
    }
    Path("node.json").write_text(json.dumps(config))
    proc = start("didvan-backup", "ledger-serve", "--config", "node.json", cwd="/data")

    def ready():
        check(proc.poll() is None, "ledger service exited")
        with socket.create_connection(((io / "address").read_text(), 7444), timeout=1):
            return True

    wait(ready, "ledger service", 10)
    return proc


def storage(pid, path, disk=Path("/sys/block/vda/stat")):
    counters = dict(line.split(":") for line in Path(f"/proc/{pid}/io").read_text().splitlines())
    stats = list(map(int, disk.read_text().split()))
    with Path(str(path) + "-wal").open("rb") as wal:
        header = wal.read(32)
        check(len(header) == 32, "short WAL")
        return {
            **{
                name: int(counters[name])
                for name in ("write_bytes", "wchar", "syscw", "read_bytes")
            },
            "wal_cycle": int.from_bytes(header[12:16], "big"),
            "wal_bytes": os.fstat(wal.fileno()).st_size,
            "vda_writes": stats[4],
            "vda_write_bytes": stats[6] * 512,
            "vda_write_ms": stats[7],
            "vda_flushes": stats[15],
            "vda_flush_ms": stats[16],
        }


def measure(core):
    snapshot = request("http://127.0.0.1:9090/api/v1/stats/snapshot", token=core_key)
    profile = snapshot["meter_profile"]
    check(profile["journal"] == "wal" and profile["synchronous"] == 2, "durability")
    return {"meter": profile, "storage": storage(core.pid, live / "edge.ledger")}


def workload(uid, core, after=False):
    take("reload" if after else "load")
    timings = []
    profile = (io / "profile").exists()
    before = measure(core) if profile else None

    def measured(_):
        start = time.monotonic()
        probe(uid, load_size)
        return (time.monotonic() - start) * 1000

    start = time.monotonic()
    with ThreadPoolExecutor(max_workers=workers) as pool:
        for n in range(8 if after else rounds):
            timings.extend(pool.map(measured, range(workers)))
            if profile and not after and (n + 1) % 10 == 0:
                emit("profile_progress", [before, measure(core)])
            if not after and n == 0:
                emit("loading")
            if not after and n + 1 == rounds // 2:
                emit("halfway", len(timings))
            time.sleep(0.13)
    timings.sort()
    duration = time.monotonic() - start
    if profile:
        emit("profile_after" if after else "profile_before", [before, measure(core)])
    emit(
        "reloaded" if after else "loaded",
        {
            "sessions": len(timings),
            "bytes": len(timings) * load_size * 2,
            "workers": workers,
            "duration_s": round(duration, 3),
            "p50_ms": round(timings[int(0.50 * len(timings))], 2),
            "p95_ms": round(timings[int(0.95 * len(timings))], 2),
            "p99_ms": round(timings[int(0.99 * len(timings))], 2),
            "max_ms": round(timings[-1], 2),
        },
    )


def transfer_config(ids):
    return {
        "ca_file": "/io/ca.pem",
        "cert_file": "/io/cert.pem",
        "key_file": "/io/key.pem",
        "local_ledger": str(live / "local.ledger"),
        "peers": {ids[node]: f"https://10.77.0.{12 + i}:7444" for i, node in enumerate(edges)},
    }


def check_roles(ids):
    ctx = ssl.create_default_context(cafile="/io/ca.pem")
    unauthenticated = http.client.HTTPSConnection("10.77.0.12", 7444, context=ctx, timeout=5)
    try:
        unauthenticated.request("GET", "/v1/ledgers/" + ids["edge1"])
        unauthenticated.getresponse()
    except (ssl.SSLError, ConnectionError, http.client.RemoteDisconnected):
        pass
    else:
        raise RuntimeError("missing client certificate accepted")
    finally:
        unauthenticated.close()
    ctx.load_cert_chain("/io/cert.pem", "/io/key.pem")
    for i, role in enumerate(edges):

        def denied(method, resource, index=i):
            conn = http.client.HTTPSConnection(
                f"10.77.0.{12 + index}", 7444, context=ctx, timeout=5
            )
            try:
                conn.connect()
                check(conn.sock.version() == "TLSv1.3", "wrong version")
                conn.request(method, "/v1/ledgers/" + resource)
                res = conn.getresponse()
                check(res.status == 403 and not res.read(), "role isolation")
            finally:
                conn.close()

        denied("GET", ids[edges[1 - i]])
        denied("PUT", ids[role] + "/" + "0" * 64)
        denied("POST", ids[role] + "/" + "0" * 64 + "/" + str(uuid.uuid4()) + "/prepare")


def post_load():
    return 4 * amount + 4 * workers * rounds * load_size


def heartbeat_age(seen, current):
    check(set(seen) == set(edges), "missing heartbeat")
    ages = [current - datetime.fromisoformat(t).timestamp() for t in seen.values()]
    check(min(ages) >= 0 and max(ages) <= 15, "stale heartbeat")
    return max(ages)


def check_soak_balance(seconds, usage, age):
    check(0 <= age <= 15, "heartbeat deadline")
    expected = {"survivor": (12 + 4 * seconds) * amount, "revoked": 4 * amount}
    check(usage == expected, "soak usage drift")


def check_soak_sample(timings, rss, pending, free):
    p95 = sorted(timings)[(95 * len(timings) - 1) // 100]
    check(p95 <= 2000 and max(timings) <= 10000, "latency budget")
    check(0 < rss <= 256 * 1024, "RSS budget")
    check(pending == 0, "pending at checkpoint")
    check(free >= 64 * 1024**2, "disk budget")
    return {
        "p95_ms": round(p95, 2),
        "max_ms": round(max(timings), 2),
        "rss_kib": rss,
        "free_mib": free // 1024**2,
        "pending": pending,
    }


def resident(process):
    check(process.poll() is None, "process exited")
    status = Path(f"/proc/{process.pid}/status").read_text()
    return int(status.split("VmRSS:")[1].split()[0])


def at_time(deadline):
    time.sleep(max(0, deadline - time.monotonic()))
    check(time.monotonic() - deadline < 2, "missed load schedule")


def soak_edge(core, agent, data):
    minutes = take("soak")
    start = time.monotonic()
    for minute in range(minutes):
        timings = []
        for tick in range(60):
            at_time(start + minute * 60 + tick)
            begin = time.monotonic()
            probe(data["survivor"])
            timings.append((time.monotonic() - begin) * 1000)
            if tick == 30:
                try:
                    probe(data["revoked"])
                except ConnectionResetError:
                    pass
                else:
                    raise RuntimeError("revoked credential accepted during soak")
        count = (minute + 1) * 60

        def settled(count=count):
            report = request("http://127.0.0.1:9090/api/v1/stats/snapshot", token=core_key)
            for key in ("users", "raw_users"):
                rows = report[key]
                if any(row["unsettled"] for row in rows):
                    return False
                actual = sorted((row["bytes_up"], row["bytes_down"]) for row in rows)
                check(actual == [(amount, amount), ((3 + count) * amount,) * 2], "node usage drift")
            return True

        wait(settled, "ledger drain", 2)
        stats = check_soak_sample(
            timings, resident(core) + resident(agent), 0, shutil.disk_usage("/data").free
        )
        emit(f"minute-{minute}", dict(stats, sessions=count))
    at_time(start + minutes * 60)
    emit("soak_done", minutes)


def soak_control(server, users, digest):
    global csrf
    group = api("inbound-groups", {"name": "soak"}, status=201)["id"]
    emit("soak_ready")
    minutes = take("soak")
    start = time.monotonic()
    for minute in range(minutes):
        timings = []
        for tick in range(6):
            at_time(start + minute * 60 + tick * 10)
            begin = time.monotonic()
            sub = request(local + "/sub/" + users["survivor"]["sub_token"] + "?format=raw")
            check(users["survivor"]["id"].encode() in sub, "inactive subscription")
            timings.append((time.monotonic() - begin) * 1000)
            begin = time.monotonic()
            request(local + "/sub/" + users["revoked"]["sub_token"], status=404)
            timings.append((time.monotonic() - begin) * 1000)
            if tick == 0:
                api("auth/logout", {}, status=204)
                csrf = None
                begin = time.monotonic()
                csrf = api(
                    "auth/login",
                    {"username": "labadmin", "password": (io / "password").read_text()},
                )["csrf_token"]
                timings.append((time.monotonic() - begin) * 1000)
                members = [] if minute % 2 else [users["survivor"]["id"]]
                begin = time.monotonic()
                updated = api(
                    f"inbound-groups/{group}", {"name": "soak", "user_ids": members}, method="PUT"
                )
                check(updated["user_ids"] == members, "group membership")
                timings.append((time.monotonic() - begin) * 1000)
        with closing(sqlite3.connect(live / "didvan.db")) as db:
            seen = dict(db.execute("SELECT name,last_seen_at FROM nodes WHERE is_local=0"))
            age = heartbeat_age(seen, time.time())
            pending = db.execute("SELECT coalesce(sum(bytes),0) FROM pending_bytes").fetchone()[0]
        used = totals()
        check(used["revoked"] == 4 * amount, "revocation drift")
        lag = (used["survivor"] - 12 * amount) / (4 * amount)
        check(minute * 60 + 35 <= lag <= minute * 60 + 54, "controller usage lag")
        stats = check_soak_sample(
            timings, resident(server), pending, shutil.disk_usage("/data").free
        )
        emit(f"minute-{minute}", dict(stats, heartbeat_s=round(age, 3), usage=used))
    at_time(start + minutes * 60)
    wait(lambda: totals()["survivor"] == (12 + 240 * minutes) * amount, "final drain", 15)
    with closing(sqlite3.connect(live / "didvan.db")) as db:
        seen = dict(db.execute("SELECT name,last_seen_at FROM nodes WHERE is_local=0"))
        check_soak_balance(minutes * 60, totals(), heartbeat_age(seen, time.time()))
        check(
            db.execute("SELECT coalesce(sum(bytes),0) FROM pending_bytes").fetchone()[0] == 0,
            "pending usage",
        )
    payload = request(remote + "/inbox/" + digest, token=Path("receiver.key").read_text())
    check(hashlib.sha256(payload).hexdigest() == digest, "vault archive drift")
    emit("soak_done", totals())


def edge(role):
    data = take("access")
    socketserver.ThreadingTCPServer.request_queue_size = 64
    echo = socketserver.ThreadingTCPServer(("127.0.0.1", 18787), Echo)
    threading.Thread(target=echo.serve_forever, daemon=True).start()
    original = original_hash = sidecar = None
    for after in (False, True):
        path = live / "edge.ledger"
        if after:
            incoming = Path("/data/incoming")
            info = wait(
                lambda incoming=incoming: json.loads((incoming / "activated.json").read_text()),
                "activation receipt",
                90,
            )
            previous = live / (".didvan-" + str(uuid.UUID(info["attempt"])) + ".previous")
            check(
                info["ledger_id"] == original
                and info["previous_sha256"] == hashlib.sha256(previous.read_bytes()).hexdigest(),
                "receipt mismatch",
            )
            check(
                ledger_state(previous) == original_hash,
                "rollback copy changed",
            )
            check(not (incoming / "pending.json").exists(), "unfinished activation")
            check(
                hashlib.sha256(path.read_bytes()).hexdigest() == info["sha256"], "wrong active hash"
            )
            emit(
                "download",
                {
                    "bytes": path.stat().st_size,
                    "sha256": info["sha256"],
                    "attempt": info["attempt"],
                },
            )
            wait(
                lambda: request("https://10.77.0.14:8443/live", status=204) or True,
                "replacement controller",
                40,
            )
            check(ledger(path) == original, "runtime identity changed")
        config = live / "edge.toml"
        config.write_text(
            f'[api]\nsecret="{core_key}"\nrest_listen="127.0.0.1:9090"\nrequire_ledger=true\n[[outbounds]]\ntag="direct"\ntype="direct"\n[route]\nfinal="direct"\n'
        )
        core = start(
            "zurvan",
            "run",
            "-c",
            "edge.toml",
            ZURVAN_LEDGER="edge.ledger",
            ZURVAN_METER_PROFILE="1" if (io / "profile").exists() else "0",
        )
        wait(lambda: request("http://127.0.0.1:9090/health") or True, "edge core", 12)
        agent = start(
            "didvan-agent",
            DIDVAN_CONTROLLER_URL=f"https://10.77.0.{14 if after else 10}:8443",
            DIDVAN_CONTROLLER_CA_FILE="/io/ca.pem",
            DIDVAN_API_KEY=data["key"],
            DIDVAN_NODE_NAME=role,
            DIDVAN_ZURVAN_TOKEN=core_key,
            DIDVAN_ZURVAN_CONFIG="edge.toml",
            DIDVAN_EDGE_READINESS="1",
            DIDVAN_EDGE_PORT="12345",
            DIDVAN_HEARTBEAT_SECS="5",
        )
        wait(lambda: request("http://127.0.0.1:19090/health") or True, "agent readiness", 23)
        probe(data["survivor"])
        if after:
            try:
                probe(data["revoked"])
            except ConnectionResetError:
                pass
            else:
                raise RuntimeError("revoked credential accepted")
            probe(data["survivor"])
            emit("rejoined", ledger(path))
            if (io / "soak_minutes").exists():
                soak_edge(core, agent, data)
            if (io / "heavy").exists():
                workload(data["survivor"], core, after=True)
            return
        probe(data["revoked"])
        original = ledger(path)
        sidecar = ledger_service(original, path)
        emit("metered", original)
        if rounds:
            workload(data["survivor"], core)
        take("freeze")
        stop(agent)
        stop(core)
        original_hash = ledger_state(path)
        emit("frozen")
        if role == "edge2":
            take("disconnect")
            stop(sidecar)
            emit("offline")
            take("reconnect")
            sidecar = ledger_service(original, path)
            with path.open("rb") as locked:
                fcntl.flock(locked, fcntl.LOCK_EX | fcntl.LOCK_NB)
                emit("online")
                take("unlock")
            emit("released")
        take("check_abort")
        check(
            ledger_state(path) == original_hash,
            "failed attempt changed ledger",
        )
        check(
            not any(Path("/data/incoming").glob("*.json")), "failed attempt left intent or receipt"
        )
        emit("unchanged")


def totals():
    with sqlite3.connect(live / "didvan.db") as db:
        return dict(db.execute("SELECT username,traffic_used_bytes FROM users"))


def origin():
    live.mkdir()
    p = controller(True)
    users = provision()
    wait(
        lambda: totals() == {"survivor": 4 * amount, "revoked": 4 * amount},
        "initial settlement",
        45,
    )
    for user in users.values():
        sub = request(local + "/sub/" + user["sub_token"] + "?format=raw")
        check(user["id"].encode() in sub, "missing initial subscription")
    ids = take("inventory")
    check_roles(ids)
    incomplete = transfer_config(ids)
    incomplete["peers"].pop(ids["edge2"])
    settings(source=str(live), ledger_transfer=incomplete)
    cli("create", expected="ledger_inventory")
    settings(source=str(live), ledger_transfer=transfer_config(ids))
    baseline = cli("create")
    check(baseline["fetched_ledgers"] == 2, "no live fetch")
    snapshot = Path("store") / baseline["file"]
    emit("settled", totals())
    if rounds:
        take("loading")
        errors = []
        for _ in range(2):
            proc = subprocess.run(
                ["/data/didvan-backup", "create"], stdout=subprocess.PIPE, check=False, timeout=25
            )
            error = json.loads(proc.stdout).get("error")
            check(
                proc.returncode != 0 and error in {"ledger", "counter_mismatch", "unsettled"},
                "inconsistent publication",
            )
            errors.append(error)
        check(
            list(Path("store").glob("*.gzb")) == [snapshot]
            and hashlib.sha256(snapshot.read_bytes()).hexdigest() == baseline["sha256"],
            "backup replaced",
        )
        emit("rejected", errors)
        if (io / "heavy").exists():
            take("settle")
        settings(source=str(live), ledger_transfer=transfer_config(ids), settle_wait_seconds=300)
        baseline = cli("create", timeout=335)
        check(
            baseline["settlement_retries"] > 0 and baseline["fetched_ledgers"] == 2,
            "no automatic retry",
        )
        emit("retry", baseline["settlement_retries"])
        wait(
            lambda: totals() == {"survivor": post_load(), "revoked": 4 * amount}, "load drain", 100
        )
        emit("drained", totals())
    check(ids == take("frozen"), "inventory changed")
    stop(p)
    local_id = ledger(live / "local.ledger")
    emit("ready", local_id)
    send_and_revoke(users, baseline)


def main():
    global client, csrf, core_key, rounds, workers, load_size
    boot()
    role = (io / "role").read_text()
    rounds = int((io / "rounds").read_text())
    if (io / "heavy").exists():
        workers, load_size = 24, 32768
    client = urllib.request.build_opener(
        urllib.request.HTTPSHandler(context=ssl.create_default_context(cafile="/io/ca.pem")),
        urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()),
    )
    csrf = None
    core_key = secrets.token_hex(32)
    for name in ("didvan-server", "didvan-backup", "didvan-agent", "zurvan"):
        if (io / name).exists():
            shutil.copyfile(io / name, name)
            Path(name).chmod(0o700)
    if role in edges:
        live.mkdir()
        edge(role)
        return
    Path("recovery.key").write_text((io / "recovery").read_text())
    Path("receiver.key").write_text((io / "receiver").read_text())
    Path("admin.key").write_text(secrets.token_hex(32))
    os.environ.update(
        DIDVAN_MASTER_KEY=(io / "master").read_text(),
        DIDVAN_RECOVERY_KEY_FILE="/data/recovery.key",
        DIDVAN_REVOCATION_LOG="/journal/revoked.enc",
    )
    if role == "origin":
        origin()
    elif role == "vault":
        vault()
    else:
        recovery()


def settings(**extra):
    config = dict(
        store="/data/store",
        restore_root="/data/restores",
        keep=3,
        listen="127.0.0.1:7001",
        admin_token_file="/data/admin.key",
        **extra,
    )
    Path("backup.json").write_text(json.dumps(config))


def cli(*args, expected=None, timeout=30):
    cmd = subprocess.run(
        ["/data/didvan-backup", *args],
        stdout=subprocess.PIPE,
        stderr=subprocess.DEVNULL,
        timeout=timeout,
        check=False,
    )
    info = json.loads(cmd.stdout)
    if (args[0] != "status" and info.get("error") != expected) or (cmd.returncode == 0) != (
        expected is None
    ):
        raise RuntimeError(f"{args[0]} failed: {info.get('error')}")
    return info


def send_and_revoke(users, report):
    wait(lambda: request(remote + "/api/status", status=404) or True, "proxy", 12)
    start_time = time.monotonic()
    check(report["fetched_ledgers"] == 2, "live fetch missing")
    check(report["journal"] and report["ledgers"] == 3 and report["locked"] == 0, "backup contents")
    peer = {"url": remote, "token_file": "/data/receiver.key"}
    settings(source=str(live), remote=peer)
    cli("send", report["file"], expected="upload")
    check(cli("status")["last_remote"] is None, "untrusted transfer")
    peer["ca_file"] = "/io/ca.pem"
    settings(source=str(live), remote=peer)
    sent = cli("send", report["file"])
    check(
        sent["sha256"] == report["sha256"] and cli("status")["last_remote"], "remote verification"
    )
    emit(
        "sent",
        {
            "sha256": report["sha256"],
            "size": sent["bytes"],
            "duration": round(time.monotonic() - start_time, 3),
        },
    )
    take("planned")
    controller(False)
    api("users/bulk", {"ids": [users["revoked"]["id"]], "action": "revoke_sub"}, status=204)
    request(local + "/sub/" + users["revoked"]["sub_token"], status=404)
    emit("revoked")


class Inbox(http.server.BaseHTTPRequestHandler):
    def forward(self):
        if not re.fullmatch("/inbox/[0-9a-f]{64}", self.path):
            self.send_response_only(404)
            self.end_headers()
            return
        length = int(self.headers.get("Content-Length", "0"))
        check(0 <= length <= 16 * 1024 * 1024, "test payload too large")
        body = self.rfile.read(length)
        upstream = http.client.HTTPConnection("127.0.0.1", 7001, timeout=25)
        upstream.request(
            self.command, self.path, body, {"Authorization": self.headers.get("Authorization", "")}
        )
        response = upstream.getresponse()
        data = response.read()
        upstream.close()
        self.send_response_only(response.status)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)
        if response.status == 200:
            payload = body if self.command == "PUT" else data
            emit(
                "cold" if self.client_address[0] == "10.77.0.14" else self.command,
                {
                    "tls": self.connection.version(),
                    "sha256": hashlib.sha256(payload).hexdigest(),
                    "bytes": len(payload),
                    "peer": self.client_address[0],
                },
            )

    do_PUT = forward
    do_GET = forward


def service(receiver, ids=None):
    settings(
        receiver_token_file="/data/receiver.key" if receiver else None,
        ledger_transfer=dict(transfer_config(ids), activate_on_restore=True) if ids else None,
    )
    start("didvan-backup", "serve", cwd="/data")
    admin = Path("admin.key").read_text()

    def management(route, body=None, status=200):
        return request(backup + route, body, status=status, token=admin)

    wait(lambda: management("/status"), "receiver", 12)
    return management, admin


def vault():
    management, _ = service(True)
    proxy = http.server.ThreadingHTTPServer(("10.77.0.11", 7443), Inbox)
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = ssl.TLSVersion.TLSv1_3
    context.load_cert_chain("/io/cert.pem", "/io/key.pem")
    proxy.socket = context.wrap_socket(proxy.socket, server_side=True)
    threading.Thread(target=proxy.serve_forever, daemon=True).start()
    info = take("start_review")
    entries = management("/status")["files"]
    check(len(entries) == 1 and not live.exists(), "empty destination")
    name = entries[0]["file"]
    route = "/files/" + name
    first = management(route + "/plan", {})
    check(first["sha256"] == info["sha256"] and first["locked"] == 0 and first["journal"], "review")
    emit("planned", first["confirmation"])
    if (io / "soak_minutes").exists():
        proxy_thread_deadline = int((io / "soak_minutes").read_text()) * 60 + 300
        time.sleep(proxy_thread_deadline)


def recovery():
    data = take("fenced")
    management, admin = service(False, data["ledgers"])
    check(not management("/status")["files"] and not live.exists(), "recovery must start empty")
    digest = data["sha256"]
    payload = request(remote + "/inbox/" + digest, token=Path("receiver.key").read_text())
    check(hashlib.sha256(payload).hexdigest() == digest, "cold readback")
    req = urllib.request.Request(
        backup + "/import", payload, {"Authorization": "Bearer " + admin}, method="PUT"
    )
    with client.open(req, timeout=30) as reply:
        name = json.load(reply)["file"]
    route = "/files/" + name
    stale = management(route + "/restore", {"confirmation": data["previous"]}, 400)
    check(stale.get("error") == "stale", "wrong rejection")
    check(not list(Path("restores").iterdir()), "stale restore published")
    final = management(route + "/plan", {})
    check(final["journal"] and final["locked"] == 1 and final["ledgers"] == 3, "revocation missing")
    check(len(final["ledger_targets"]) == 2, "node targets missing")
    failed = management(route + "/restore", {"confirmation": final["confirmation"]}, 400)
    check(
        failed.get("error") == "ledger_delivery" and not list(Path("restores").iterdir()),
        "partial publication",
    )
    emit("blocked")
    take("busy")
    check(final["activate_on_restore"], "missing activation plan")
    busy = management(route + "/restore", {"confirmation": final["confirmation"]}, 400)
    check(
        busy.get("error") == "ledger_activation" and not list(Path("restores").iterdir()),
        "busy ledger published",
    )
    emit("busy_blocked")
    take("retry")
    result = management(route + "/restore", {"confirmation": final["confirmation"]})
    check(result["status"] == "verified" and len(result["staged_ledgers"]) == 2, "restore")
    check(result["activated_ledgers"] == result["staged_ledgers"], "activation receipts")
    emit(
        "receipts",
        {
            k: dict(v, attempt=result["activation_id"])
            for k, v in result["activated_ledgers"].items()
        },
    )
    (Path("restores") / name.removesuffix(".gzb")).rename(live)
    check(totals() == {"survivor": post_load(), "revoked": 4 * amount}, "usage drift")
    with sqlite3.connect(live / "didvan.db") as db:
        seen = dict(db.execute("SELECT name,last_seen_at FROM nodes WHERE is_local=0"))
        check(
            db.execute("SELECT status FROM users WHERE username='revoked'").fetchone()
            == ("disabled",),
            "revoked active",
        )
        check(
            db.execute("SELECT count(*) FROM admin_sessions").fetchone() == (0,), "session restored"
        )
    for role, identity in data["ledgers"].items():
        path = live / "ledgers" / (identity + ".db")
        check(ledger(path) == identity, "ledger changed")
        if role == "local":
            shutil.copyfile(path, live / "local.ledger")
    server = controller(False)
    emit(
        "restored",
        {
            "duration_ms": result["duration_ms"],
            "ledgers": result["ledgers"],
            "locked": result["locked"],
        },
    )
    wait(
        lambda: totals() == {"survivor": post_load() + 8 * amount, "revoked": 4 * amount},
        "post-restore accounting",
        45,
    )
    nodes = {n["name"]: n for n in api("nodes") if not n["is_local"]}
    check(
        set(nodes) == set(edges) and all(n["status"] == "online" for n in nodes.values()),
        "node readiness",
    )
    with sqlite3.connect(live / "didvan.db") as db:
        current = dict(db.execute("SELECT name,last_seen_at FROM nodes WHERE is_local=0"))
        check(all(current[n] > seen[n] for n in edges), "stale agent heartbeats")
    users = data["users"]
    request(local + "/sub/" + users["revoked"]["sub_token"], status=404)
    subscription = request(local + "/sub/" + users["survivor"]["sub_token"] + "?format=raw")
    check(users["survivor"]["id"].encode() in subscription, "subscription missing")
    emit("complete", totals())
    if (io / "soak_minutes").exists():
        soak_control(server, users, digest)
    if (io / "heavy").exists():
        expected = post_load() + 8 * amount + 4 * 8 * workers * load_size
        wait(
            lambda: totals() == {"survivor": expected, "revoked": 4 * amount},
            "renewed settlement",
            150,
        )
        emit("resettled", totals())


if __name__ == "__main__":
    if os.getpid() != 1 or Path(__file__) != Path("/init"):
        raise SystemExit("VM init only")
    try:
        main()
    except (
        OSError,
        RuntimeError,
        ValueError,
        LookupError,
        sqlite3.Error,
        subprocess.SubprocessError,
        http.client.HTTPException,
    ) as failure:
        traceback.print_exc()
        if (io / "role").exists():
            frame = traceback.extract_tb(failure.__traceback__)[-1]
            emit("failed", [type(failure).__name__, frame.name, frame.lineno])
    time.sleep(300)
