import hashlib
import http.cookiejar
import json
import os
from pathlib import Path
import secrets
import socket
import sqlite3
import subprocess
import sys
import tempfile
import time
import urllib.request


def check(ok, label):
    if not ok:
        raise RuntimeError(label)


def run(directory):
    migrate = directory / "didvan-migrate"
    server = directory / "didvan-server"
    password = secrets.token_urlsafe(27) + "Aa9!"
    with tempfile.TemporaryDirectory() as work:
        root = Path(work)
        env = dict(PATH=os.environ["PATH"], HOME=work,
                   DIDVAN_MASTER_KEY=secrets.token_hex(32),
                   DIDVAN_INIT_USERNAME="bootstrap", DIDVAN_INIT_PASSWORD=password)
        source = root / "synthetic.json"
        target = root / "candidate"
        users = []
        for i in range(8000):
            status = ["disabled", "limited", "expired", "on_hold", "active"][i % 5]
            users.append(dict(id=i + 1, username=f"user{i:05}", admin_id=7, status=status,
                              data_limit=1000, used_traffic=1000 if status == "limited" else 700,
                              expire="2020-01-01T00:00:00Z" if status == "expired" else None,
                              on_hold_expire_duration=3600 if status == "on_hold" else None,
                              data_limit_reset_strategy="no_reset", sub_revoked_at=None,
                              proxy_settings={}))
        source.write_text(json.dumps(dict(source_panel="PasarGuard", schema_version="5.6.0",
                                          engine="SQLite", admins=[dict(id=7, username="owner")],
                                          users=users)))
        digest = hashlib.sha256(source.read_bytes()).digest()
        command = [migrate, "pasarguard", "--source", source, "--target", target, "--batch", "100"]

        def launch():
            result = subprocess.run(command, cwd=root, env=env, capture_output=True, timeout=90)
            report = json.loads(result.stdout)
            check(result.returncode == 0, report.get("error", "migration failed"))
            return report

        plan = launch()
        check(not target.exists(), "plan wrote destination")
        command.extend(["--confirm", plan["confirmation"]])
        partial = root / ".candidate.partial" / "didvan.db"
        proc = subprocess.Popen(command, cwd=root, env=env, stdout=subprocess.DEVNULL)
        try:
            deadline = time.monotonic() + 40
            while proc.poll() is None and time.monotonic() < deadline:
                if partial.exists():
                    try:
                        with sqlite3.connect(partial.as_uri() + "?mode=ro", uri=True, timeout=0.1) as db:
                            count = db.execute("SELECT position FROM migration_job").fetchone()
                        db.close()
                        if count and 101 <= count[0] < 7900:
                            proc.kill()
                            break
                    except sqlite3.Error:
                        pass
                time.sleep(0.01)
        finally:
            if proc.poll() is None:
                proc.kill()
            proc.wait(timeout=10)
        check(proc.returncode == -9 and not target.exists(), "partial output was published")
        with sqlite3.connect(partial.as_uri() + "?mode=ro", uri=True) as db:
            position = db.execute("SELECT position FROM migration_job").fetchone()[0]
            check(db.execute("SELECT count(*) FROM users").fetchone()[0] == position - 2,
                  "checkpoint was not atomic")
        db.close()
        check(100 < position < 8002, "did not interrupt a batch run")
        print("PASS SIGKILL after", position - 1, "source rows, checkpoint consistent")
        result = launch()
        check(result["status"] == "verified" and result["written"] == 8001, "resume")
        check(launch() == result, "repeat")
        check(digest == hashlib.sha256(source.read_bytes()).digest(), "source changed")
        print("PASS 8001 rows verified after restart and replay, source hash unchanged")
        with socket.socket() as sock:
            sock.bind(("127.0.0.1", 0))
            addr = "127.0.0.1:" + str(sock.getsockname()[1])
        env.pop("DIDVAN_INIT_USERNAME")
        env.pop("DIDVAN_INIT_PASSWORD")
        env.update(DIDVAN_LISTEN=addr, DIDVAN_ZURVAN_BIN="/nonexistent/zurvan",
                   DIDVAN_ZURVAN_API="http://127.0.0.1:1")
        proc = subprocess.Popen([server], cwd=target, env=env,
                                stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        try:
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}),
                                                 urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))
            base = "http://" + addr
            for _ in range(300):
                try:
                    with opener.open(base + "/live", timeout=1) as response:
                        if response.status == 204:
                            break
                except OSError:
                    time.sleep(0.1)
            else:
                raise RuntimeError("local server startup")
            request = urllib.request.Request(base + "/api/v1/auth/login",
                                             json.dumps(dict(username="bootstrap", password=password)).encode(),
                                             {"Content-Type": "application/json"})
            with opener.open(request, timeout=10) as response:
                check(response.status == 200, "login")
            with opener.open(base + "/api/v1/users", timeout=30) as response:
                records = json.load(response)
            check(len(records) == len(users), "user count after startup")
            indexed = {u["username"]: u for u in records}
            for user in users:
                actual = indexed[user["username"]]
                check(actual["status"] == user["status"]
                      and actual["traffic_used_bytes"] == user["used_traffic"]
                      and actual["traffic_limit_bytes"] == 1000 and actual["owner_admin_id"], "user drift")
            print("PASS didvan-server startup, login and API readback of 8000 accounts across five states")
        finally:
            proc.terminate()
            proc.wait(timeout=15)


if __name__ == "__main__":
    run(Path(sys.argv[1]).resolve())
