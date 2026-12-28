import concurrent.futures
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import time
import tomllib
from urllib.parse import urlsplit

import requests


def endpoint(value):
    parsed = urlsplit(value)
    if (
        not parsed.hostname
        or parsed.username
        or parsed.password
        or parsed.fragment
        or parsed.query
    ):
        raise ValueError("Invalid probe URL")
    if parsed.scheme != "https" and not (
        parsed.scheme == "http" and parsed.hostname in {"127.0.0.1", "127.0.0.2", "::1"}
    ):
        raise ValueError("Use HTTPS or a loopback test server")
    return value


def exchange(url, port, root):
    data = os.urandom(65536)
    output = root / "reply"
    result = subprocess.run(
        [
            "curl",
            "-q",
            "--silent",
            "--noproxy",
            "",
            "--socks5-hostname",
            f"127.0.0.1:{port}",
            "--max-time",
            "10",
            "--max-filesize",
            str(len(data)),
            "--data-binary",
            "@-",
            "--output",
            str(output),
            "--write-out",
            "%{json}",
            "--url",
            url,
        ],
        input=data,
        capture_output=True,
        timeout=12,
        env={"PATH": os.environ["PATH"]},
    )
    if result.returncode:
        return "timeout" if result.returncode == 28 else "transport"
    stats = json.loads(result.stdout)
    if stats["http_code"] != 200 or output.read_bytes() != data:
        return "response"
    return dict(
        latency=round(stats["time_starttransfer"] * 1000),
        down_bps=max(1, int(stats["speed_download"])),
        up_bps=max(1, int(stats["speed_upload"])),
    )


def measure(item, targets, core):
    result = dict(
        host=item["host"], revision=item["revision"], targets=0, failure="startup"
    )
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        try:
            cfg = item["config"]
            parsed = tomllib.loads(cfg)
            if (
                set(parsed) - {"log", "inbounds", "outbounds", "route"}
                or len(parsed["inbounds"]) != 1
            ):
                return result
            listener = parsed["inbounds"][0]
            if (
                listener["listen"] != "127.0.0.1"
                or listener["type"] != "mixed"
                or parsed["route"] != {"final": "proxy"}
            ):
                return result
            routes = parsed["outbounds"]
            if (
                len(routes) != 3
                or routes[1].get("outbounds") != [routes[0]["tag"]]
                or routes[0]["type"] in {"direct", "block"}
            ):
                return result
            with socket.socket() as reserve:
                reserve.bind(("127.0.0.1", 0))
                port = reserve.getsockname()[1]
            path = root / "client.toml"
            path.write_text(
                cfg.replace("listen_port = 10808", f"listen_port = {port}", 1)
            )
            child = subprocess.Popen(
                [core, "run", "-c", str(path)],
                cwd=root,
                env={"PATH": os.environ["PATH"], "HOME": folder},
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            try:
                for _ in range(60):
                    if child.poll() is not None:
                        return result
                    try:
                        socket.create_connection(
                            ("127.0.0.1", port), timeout=0.1
                        ).close()
                        break
                    except OSError:
                        time.sleep(0.05)
                else:
                    return result
                samples = [exchange(url, port, root) for url in targets]
                ok = [s for s in samples if isinstance(s, dict)]
                if ok:
                    result.update(
                        targets=len(ok),
                        failure=None,
                        **min(ok, key=lambda s: s["latency"]),
                    )
                else:
                    result["failure"] = samples[0]
            finally:
                child.terminate()
                try:
                    child.wait(timeout=2)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
        except (ValueError, KeyError, OSError, subprocess.SubprocessError):
            return result
    return result


def run():
    api = endpoint(os.environ["DIDVAN_PANEL"]).rstrip("/") + "/api/v1/probe/routes"
    targets = [endpoint(url) for url in os.environ["DIDVAN_ECHO_URLS"].split(",")]
    if len(targets) != 2 or len({urlsplit(url).hostname for url in targets}) != 2:
        raise ValueError("Two independent echo servers are required")
    core = str(Path(os.environ["ZURVAN_BIN"]).resolve(strict=True))
    session = requests.Session()
    session.trust_env = False
    session.headers["Authorization"] = "Bearer " + os.environ["DIDVAN_PROBE_KEY"]
    plan = session.get(api, timeout=15, allow_redirects=False)
    if plan.status_code != 200:
        raise RuntimeError(f"Plan unavailable ({plan.status_code})")
    doc = plan.json()
    with concurrent.futures.ThreadPoolExecutor(max_workers=4) as pool:
        items = list(pool.map(lambda item: measure(item, targets, core), doc["items"]))
    response = session.post(
        api, json=dict(run=doc["run"], items=items), timeout=15, allow_redirects=False
    )
    if response.status_code != 200:
        raise RuntimeError(f"Report rejected ({response.status_code})")
    print(
        json.dumps(
            dict(
                **response.json(),
                tested=len(items),
                healthy=sum(bool(r["targets"]) for r in items),
            )
        )
    )
    return items


if __name__ == "__main__":
    run()
