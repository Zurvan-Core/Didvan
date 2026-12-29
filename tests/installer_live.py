import json
import os
import signal
import subprocess
import sys
import tempfile
import time
import urllib.request
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import installer as inst
import pair


class Live(inst.Stack):
    process = None

    def owner(self, path):
        pass

    def ctl(self, command, *args):
        if command == "start":
            executable = self.current / inst.ROLES[self.role]
            args = [executable]
            if self.role == "core":
                args += ["run", "-c", "zurvan.toml"]
            env = dict(line.split("=", 1) for line in self.env.read_text().splitlines())
            env["PATH"] = f"{self.current}:/usr/bin:/bin"
            self.process = subprocess.Popen(
                args, env=env, cwd=self.state / "data", start_new_session=True, stdout=subprocess.DEVNULL
            )
        elif command == "stop" and self.process is not None:
            if self.process.poll() is None:
                os.killpg(self.process.pid, signal.SIGTERM)
                self.process.wait(timeout=15)
            self.process = None
        elif command == "is-active":
            assert self.process.poll() is None, "Service exited"


def edge_test(panel, bundle, public):
    client = urllib.request.build_opener(
        urllib.request.ProxyHandler({}), urllib.request.HTTPCookieProcessor()
    )
    base = "http://127.0.0.1:8443"
    headers = {"Content-Type": "application/json"}

    def call(path, data):
        request = urllib.request.Request(base + "/api/v1" + path, json.dumps(data).encode(), headers)
        with client.open(request, timeout=10) as response:
            return json.loads(response.read() or b"{}")

    env = dict(line.split("=", 1) for line in panel.env.read_text().splitlines())
    login = call("/auth/login", {"username": "admin", "password": env["DIDVAN_INIT_PASSWORD"]})
    headers["X-CSRF-Token"] = login["csrf_token"]
    node = call(
        "/nodes",
        {
            "name": "edgeA",
            "address": "192.0.2.1",
            "api_port": 9090,
            "tags": [],
            "country_code": "ZZ",
            "lat": 0,
            "lon": 0,
        },
    )
    key = call("/system/api-keys", {"name": "edge:" + node["id"], "scope": "read_only"})
    call("/zurvan/stop", {})
    edge = Live(panel.base.parents[2] / "edge")
    edge.unit.parent.mkdir(parents=True)
    try:
        edge.install(
            "edge",
            "v1.0.1",
            bundle,
            public,
            {
                "DIDVAN_NODE_NAME": "edgeA",
                "DIDVAN_API_KEY": key["raw_token"],
                "DIDVAN_CONTROLLER_URL": base,
            },
        )
        edge.ready()
        assert (edge.state / "ledger/core.ledger").is_file()
        print("PASS enrolled edge and lease readiness", flush=True)
    finally:
        edge.ctl("stop")


def main():
    bundle = Path(sys.argv[1])
    metadata = {"didvan": sys.argv[2], "zurvan": sys.argv[3], "platform": "linux-x86_64"}
    os.umask(0o077)
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        private, public = root / "temp.key", root / "public.pem"
        subprocess.run(["openssl", "genrsa", "-out", private, "2048"], check=True)
        subprocess.run(["openssl", "pkey", "-in", private, "-pubout", "-out", public], check=True)
        pair.sign(bundle, metadata, "v1.0.0", private)
        for role in ["core", "panel"]:
            stack = Live(root / role)
            stack.unit.parent.mkdir(parents=True)
            try:
                stack.install(role, "v1.0.0", bundle, public, {})
                time.sleep(2)
                stack.ready()
                stack.change("backup")
                stack.ready()
                if role == "panel":
                    assert inst.schema(stack.state / "data")
                    pair.sign(bundle, metadata, "v1.0.1", private)
                    stack.change("update", "v1.0.1", bundle)
                    stack.change("rollback")
                    assert stack.current.readlink() == Path("v1.0.0")
                    stack.ready()
                    edge_test(stack, bundle, public)
                print("PASS", role, "service and persistent restart", flush=True)
            finally:
                stack.ctl("stop")
        for name in (inst.MANIFEST, inst.SIGNATURE):
            (bundle / name).unlink()


if __name__ == "__main__":
    main()
