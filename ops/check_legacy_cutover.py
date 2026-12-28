import argparse
import hmac
import http.client
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import tempfile
from urllib.parse import urlsplit
from uuid import UUID


def require(condition):
    if not condition:
        raise ValueError()


def request(address, url, expected):
    host, port = address.split(":")
    require(host == "127.0.0.1" and 0 < int(port) < 65536)
    parsed = urlsplit(url)
    require(parsed.scheme == "https" and parsed.hostname and not parsed.username
            and not parsed.password and not parsed.fragment and not parsed.query)
    connection = http.client.HTTPConnection(host, int(port), timeout=5)
    try:
        connection.request("GET", parsed.path, headers={"Host": parsed.netloc, "User-Agent": "sing-box"})
        response = connection.getresponse()
        require(response.status == expected and response.getheader("Location") is None)
        body = response.read(4_194_305)
        require(len(body) <= 4_194_304)
        return response.headers, body
    finally:
        connection.close()


def probe(config, source):
    require(config.is_file() and config.stat().st_mode & 0o077 == 0 and config.stat().st_size <= 1_048_576)
    spec = json.loads(config.read_bytes())
    require(set(spec) == {"panel", "links", "agents", "accounts"})
    agents, accounts = spec["agents"], spec["accounts"]
    require(isinstance(agents, list) and agents and len(set(agents)) == len(agents))
    require(not {spec["panel"], spec["links"]}.intersection(agents))
    require(isinstance(accounts, list) and accounts)
    for endpoint in [spec["panel"], *agents]:
        request(endpoint, "https://localhost/health", 200)
    database = (source / "didvan.db").resolve().as_uri() + "?mode=ro&immutable=1"
    db = sqlite3.connect(database, uri=True)
    try:
        verified = set()
        for row in accounts:
            user = str(UUID(row["user_id"]))
            require(user not in verified and type(row["used"]) is int and type(row["total"]) is int)
            expected = (row["used"], row["total"])
            actual = db.execute("SELECT u.traffic_used_bytes, u.traffic_limit_bytes FROM users u "
                                "JOIN legacy_subscriptions l ON l.user_id=u.id "
                                "WHERE u.id=? AND l.revoked_at IS NULL AND u.status IN ('active','on_hold')",
                                (user,)).fetchone()
            require(actual == expected)
            valid, revoked = row["valid"], row["revoked"]
            require(urlsplit(valid).netloc == urlsplit(revoked).netloc and valid != revoked)
            require(urlsplit(valid).path.rstrip("/").rsplit("/", 1)[0] == urlsplit(revoked).path.rstrip("/").rsplit("/", 1)[0])
            request(spec["links"], revoked, 404)
            headers, body = request(spec["links"], valid, 200)
            require("no-store" in headers.get("Cache-Control", ""))
            fields = dict(item.strip().split("=", 1) for item in headers["subscription-userinfo"].split(";"))
            require((int(fields["upload"]) + int(fields["download"]), int(fields["total"])) == expected)
            routes = [item for item in json.loads(body)["outbounds"] if "server" in item]
            require(routes and all(item["type"] == "vless" and item["uuid"] == user for item in routes))
            with tempfile.TemporaryDirectory() as work:
                profile = Path(work) / "profile.json"
                profile.write_bytes(body)
                subprocess.run(["sing-box", "check", "-c", profile], cwd=work,
                               env=dict(PATH=os.environ["PATH"], HOME=work), check=True,
                               stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=12)
            verified.add(user)
        return dict(accounts=len(verified), agents=len(agents))
    finally:
        db.close()


def guard(args):
    command = [args.binary, "rollback", "--source", args.source, "--target", args.target]

    def plan():
        output = subprocess.run(command, capture_output=True, check=True, timeout=120)
        require(hmac.compare_digest(json.loads(output.stdout)["confirmation"], args.confirm))

    plan()
    try:
        counts = probe(args.checks, args.source)
    except Exception:
        output = subprocess.run([*command, "--confirm", args.confirm], capture_output=True, check=True, timeout=120)
        require(json.loads(output.stdout)["status"] == "rolled_back")
        return dict(status="quarantined")
    plan()
    return dict(status="checked", **counts)


def main():
    parser = argparse.ArgumentParser(description="Check an isolated rehearsal against an unchanged offline candidate")
    parser.add_argument("checks", type=Path)
    parser.add_argument("binary", type=Path)
    parser.add_argument("action", choices=["rollback"])
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--target", type=Path, required=True)
    parser.add_argument("--confirm", required=True)
    args = parser.parse_args()
    try:
        report = guard(args)
    except Exception:
        report = dict(status="reconcile")
    print(json.dumps(report))
    return 0 if report["status"] == "checked" else 1


if __name__ == "__main__":
    raise SystemExit(main())
