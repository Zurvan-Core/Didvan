import hashlib
import json
import os
import shlex
import sqlite3
import ssl
import subprocess
from contextlib import closing
from pathlib import Path
from urllib.parse import parse_qsl, urlencode, urlsplit


def pin_lab_certificates(uri):
    def fingerprint(path):
        der = ssl.PEM_cert_to_DER_cert(Path(path).read_text())
        return hashlib.sha256(der).hexdigest()

    link = urlsplit(uri)
    query = dict(parse_qsl(link.query, keep_blank_values=True))
    extra = json.loads(query["extra"])
    down = extra["downloadSettings"]
    if query["security"] == "tls":
        query["pcs"] = fingerprint("leaf.crt")
    if down["security"] == "tls":
        cert = "down.crt" if Path("down.crt").exists() else "leaf.crt"
        down["tlsSettings"]["pinnedPeerCertSha256"] = fingerprint(cert)
        query["extra"] = json.dumps(extra, separators=(",", ":"))
    if query["security"] != "tls" and down["security"] != "tls":
        return uri
    return link._replace(query=urlencode(query)).geturl()


def start_throne(uri, extra, start, wait_for):
    binary = Path(os.environ["DIDVAN_THRONE"]).resolve()
    ctl = os.environ.get("DIDVAN_THRONECTL", "thronectl")
    data = Path.cwd() / "throne"
    data.mkdir(mode=0o700)
    env = dict(
        LC_ALL="C.UTF-8",
        LD_LIBRARY_PATH=str(binary.parent / "usr/lib"),
        SSL_CERT_FILE=str(Path("lab.crt").resolve()),
    )
    api = "127.0.0.1:19095"
    flags = ["--data-dir", str(data)]
    proc = start(
        [str(binary), "--headless", *flags, "--api-listen", api, "--no-resume"],
        **env,
    )
    env.update(HOME=str(Path.cwd()), PATH=os.environ["PATH"])

    def cli(command):
        return subprocess.run(
            [binary, command, *flags], env=env, capture_output=True, timeout=5, text=True
        )

    wait_for(lambda: cli("--health").returncode == 0, 20)
    connection = cli("--print-connection")
    connection.check_returncode()
    for arg in shlex.split(connection.stdout):
        key, _, value = arg.partition("=")
        if key in {"THRONE_ADDR", "THRONE_KEY_FILE"}:
            env[key] = value
    assert env["THRONE_ADDR"] == api
    assert Path(env["THRONE_KEY_FILE"]).resolve().is_relative_to(data)

    def call(*args, body=None):
        return subprocess.check_output(
            [ctl, "--json", "--timeout", "30s", *args],
            env=env,
            input=body,
            timeout=35,
            text=True,
        )

    imported = json.loads(call("import", "-", body=pin_lab_certificates(uri) + "\n"))
    assert imported["imported"] == 1
    call("connect", str(imported["profile_ids"][0]))
    status = json.loads(call("status"))
    assert status["state"] == "running" and not status["tun"]
    assert status["capabilities"]["headless"]
    database = (data / "config/throne.db").as_uri() + "?mode=ro"
    with closing(sqlite3.connect(database, uri=True)) as db:
        raw = db.execute(
            "SELECT outbound_json FROM profiles WHERE id=?",
            (imported["profile_ids"][0],),
        ).fetchone()[0]
    saved = json.loads(raw)["streamSettings"]["xhttpSettings"]["extra"]
    if isinstance(saved, str):
        saved = json.loads(saved)
    for expected, actual in (
        (extra, saved),
        (
            extra["downloadSettings"]["xhttpSettings"],
            saved["downloadSettings"]["xhttpSettings"],
        ),
    ):
        assert actual.get("xPaddingBytes") == expected.get("xPaddingBytes")
        assert {k: str(v) for k, v in actual.get("xmux", {}).items()} == {
            k: str(v) for k, v in expected.get("xmux", {}).items()
        }
    print("PASS Throne imported both XMUX and padding settings")
    return proc, int(status["inbound"]["port"])
