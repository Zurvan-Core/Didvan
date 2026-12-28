import argparse
import contextlib
import hashlib
import http.client
import json
import os
import re
import secrets
import socket
import subprocess
import tempfile
import time
from pathlib import Path
from urllib.parse import urlsplit

SOURCE = "https://github.com/Zurvan-Core/Didvan.git"
BRANCH = "rustops-edge"
PATH = "/projects/didvanedge"
KEYS = {"DIDVAN_CONTROLLER_URL", "DIDVAN_NODE_NAME", "DIDVAN_API_KEY", "DIDVAN_ZURVAN_TOKEN"}
ACTIVE = {"queued", "pending", "running", "deploying", "building", "cloning", "staging", "activating"}


def require(ok, message):
    if not ok:
        raise RuntimeError(message)


class UnixConnection(http.client.HTTPConnection):
    def connect(self):
        self.sock = socket.socket(socket.AF_UNIX)
        self.sock.settimeout(60)
        self.sock.connect(self.host)


def request(sock, path, payload=None):
    with contextlib.closing(UnixConnection(str(sock))) as conn:
        body = None if payload is None else json.dumps(payload)
        conn.request("GET" if body is None else "POST", "/api/v1" + path, body,
                     {"Content-Type": "application/json", "Host": "localhost"})
        res = conn.getresponse()
        if path == PATH and res.status == 404:
            return None
        require(200 <= res.status < 300, f"RustOps {path} HTTP {res.status}")
        return json.load(res)


@contextlib.contextmanager
def tunnel(host):
    with tempfile.TemporaryDirectory(dir="/tmp") as tmp:
        sock = Path(tmp) / "cli.sock"
        cmd = ["ssh", "-NT", "-oBatchMode=yes", "-oStrictHostKeyChecking=yes",
               "-oExitOnForwardFailure=yes", "-oConnectTimeout=12", "-oForwardAgent=no",
               "-L", f"{sock}:/run/rustops/cli.sock", host]
        with subprocess.Popen(cmd, stdin=subprocess.DEVNULL) as proc:
            try:
                for _ in range(160):
                    require(proc.poll() is None, "SSH tunnel failed")
                    if sock.is_socket():
                        yield sock
                        return
                    time.sleep(0.1)
                raise RuntimeError("SSH tunnel timeout")
            finally:
                proc.terminate()
                try:
                    proc.wait(5)
                except subprocess.TimeoutExpired:
                    proc.kill()


def validate(nodes):
    require(isinstance(nodes, list) and nodes, "empty inventory")
    for field in ("host", "name"):
        values = [node[field] for node in nodes]
        require(all(re.fullmatch(r"[a-zA-Z0-9][a-zA-Z0-9._-]{0,62}", v) for v in values)
                and len(set(v.lower() for v in values)) == len(values), "invalid or repeated identity")
    for node in nodes:
        urls = node["controllers"]
        require(isinstance(urls, list) and 1 <= len(urls) <= 8, "invalid controllers")
        for value in urls:
            url = urlsplit(value)
            require(re.fullmatch(r"https://[A-Za-z0-9.-]+(:[0-9]+)?", value)
                    and url.hostname and url.port != 0, "use HTTPS controller origins")
        require(re.fullmatch("[A-Z][A-Z0-9_]+", node["key_env"]), "invalid key variable")


def prepare(api, node, apply):
    identity = hashlib.sha256(",".join(node["controllers"]).encode()).hexdigest()[:16]
    spec = dict(slug="didvanedge", name="didvanedge-" + node["name"] + "-" + identity, repository_url=SOURCE,
                branch=BRANCH, runtime="compose", compose_file="docker-compose.yml",
                auto_deploy=False, shared_network=False)
    for field in ("credential_id", "registry_credential_id"):
        if field in node:
            spec[field] = node[field]
    data = api(PATH)
    if data is not None:
        require(all(data["project"].get(k) == v for k, v in spec.items()),
                "existing project identity or source mismatch")
        keys = {s["key"] for s in data["secrets"]}
        require(not keys or keys == KEYS, "unexpected or partial secrets")
        require(not any(d["state"] in ACTIVE
                        for d in data["deployments"]), "deployment already active")
        if not keys and data["deployments"]:
            raise RuntimeError("restore original credentials before deployment")
        if keys:
            return
    if not apply:
        return
    token = os.environ.get(node["key_env"], "")
    require(re.fullmatch(r"[A-Za-z0-9._~-]{24,512}", token), "missing or invalid node key")
    if data is None:
        api("/projects", spec)
    values = dict(DIDVAN_NODE_NAME=node["name"], DIDVAN_CONTROLLER_URL=",".join(node["controllers"]),
                  DIDVAN_API_KEY=token, DIDVAN_ZURVAN_TOKEN=secrets.token_hex(32))
    api(PATH + "/secrets/bulk", dict(dotenv="".join(f"{k}={v}\n" for k, v in values.items()),
                                     replace_all=False))


def deploy(api, revision):
    require(api(PATH + "/deploy/dry-run", {})["ready_to_deploy"], "preflight failed")
    job = api(PATH + "/deploy", {"rollback_on_failure": True})
    for _ in range(240):
        dep = api("/deployments/" + job["deployment_id"])["deployment"]
        if dep["state"] == "succeeded":
            require(dep["commit_sha"] == revision and dep["health_result"] not in (None, "", "skipped"),
                    "release drift or missing health verification")
            return
        require(dep["state"] in ACTIVE,
                "deployment failed or rolled back")
        time.sleep(3)
    raise RuntimeError("deployment timeout, inspect RustOps before retry")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("inventory", type=Path)
    parser.add_argument("--apply", action="store_true")
    args = parser.parse_args()
    nodes = json.loads(args.inventory.read_text())
    validate(nodes)
    revision = subprocess.check_output(["git", "ls-remote", "--exit-code", SOURCE,
                                        "refs/heads/" + BRANCH], text=True).split()[0]
    for node in nodes:
        print(node["name"], revision, flush=True)
        with tunnel(node["host"]) as sock:
            def api(path, body=None):
                return request(sock, path, body)
            prepare(api, node, args.apply)
            if args.apply:
                deploy(api, revision)
                print("confirmed", flush=True)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, KeyError, RuntimeError, subprocess.SubprocessError) as err:
        raise SystemExit(str(err) if isinstance(err, RuntimeError) else type(err).__name__) from None
