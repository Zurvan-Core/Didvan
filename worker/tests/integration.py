import json
import os
import secrets
import shutil
import socket
import socketserver
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import uuid
from contextlib import ExitStack, contextmanager
from datetime import UTC, datetime, timedelta
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import requests
from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec

if socket.if_nameindex() != [(1, "lo")] or not __debug__:
    raise SystemExit("Require isolated loopback and assertions enabled")
binaries = Path(sys.argv[1]).resolve()
workerd = Path(sys.argv[2]).resolve()
root = Path(__file__).resolve().parents[1]
edge = "edge.example.invalid"
origin = "origin.example.invalid"
hits = []


class Echo(socketserver.BaseRequestHandler):
    def handle(self):
        hits.append(1)
        while data := self.request.recv(65536):
            self.request.sendall(data)


def issue(name, expired=False, parent=None):
    key = ec.generate_private_key(ec.SECP256R1())
    subject = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, name)])
    issuer, signer = parent if parent else (subject, key)
    now = datetime.now(UTC)
    cert = (
        x509.CertificateBuilder()
        .subject_name(subject)
        .issuer_name(issuer)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - timedelta(days=2))
        .not_valid_after(now + timedelta(days=-1 if expired else 1))
        .add_extension(
            x509.BasicConstraints(ca=not parent, path_length=None), critical=True
        )
        .add_extension(
            x509.SubjectAlternativeName([x509.DNSName(name + ".example.invalid")]),
            critical=False,
        )
        .add_extension(
            x509.SubjectKeyIdentifier.from_public_key(key.public_key()), critical=False
        )
        .add_extension(
            x509.AuthorityKeyIdentifier.from_issuer_public_key(signer.public_key()),
            critical=False,
        )
        .add_extension(
            x509.KeyUsage(
                digital_signature=True,
                content_commitment=False,
                key_encipherment=False,
                data_encipherment=False,
                key_agreement=False,
                key_cert_sign=not parent,
                crl_sign=not parent,
                encipher_only=False,
                decipher_only=False,
            ),
            critical=True,
        )
        .sign(signer, hashes.SHA256())
    )
    Path(name + ".pem").write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    if parent:
        Path(name + ".key").write_bytes(
            key.private_bytes(
                serialization.Encoding.PEM,
                serialization.PrivateFormat.PKCS8,
                serialization.NoEncryption(),
            )
        )
    return subject, key


@contextmanager
def process(args, log, port, host="127.0.0.1", **env):
    with (
        open(log, "wb") as target,
        subprocess.Popen(
            args,
            stdout=target,
            stderr=target,
            env={
                **env,
                "PATH": os.environ["PATH"],
                "HOME": os.getcwd(),
                "SSL_CERT_FILE": str(Path("ca.pem").resolve()),
            },
        ) as proc,
    ):
        try:
            until = time.monotonic() + 5
            while proc.poll() is None and time.monotonic() < until:
                try:
                    socket.create_connection((host, port), timeout=0.2).close()
                    break
                except OSError:
                    time.sleep(0.04)
            else:
                raise RuntimeError(f"{log} listener unavailable")
            yield proc
        finally:
            proc.terminate()
            try:
                proc.wait(timeout=4)
            except subprocess.TimeoutExpired:
                proc.kill()


def exchange():
    with socket.create_connection(("127.0.0.1", 19080), timeout=7) as sock:
        sock.sendall(bytes([5, 1, 0]))
        assert sock.recv(2, socket.MSG_WAITALL) == bytes([5, 0])
        sock.sendall(bytes([5, 1, 0, 1, 127, 0, 0, 1]) + (18787).to_bytes(2, "big"))
        ack = sock.recv(10, socket.MSG_WAITALL)
        if len(ack) != 10 or ack[1] != 0:
            return False
        data = os.urandom(65536)
        sock.sendall(data)
        with sock.makefile("rb") as reader:
            return reader.read(len(data)) == data


def check_direct(token):
    context = ssl.create_default_context(cafile="ca.pem")
    for path, credential in [
        ("/service", ""),
        ("/service", "0" * 64),
        ("/other", token),
        ("/service?x=1", token),
    ]:
        with (
            socket.create_connection(("127.0.0.1", 443), timeout=3) as raw,
            context.wrap_socket(raw, server_hostname=origin) as conn,
        ):
            headers = [
                f"GET {path} HTTP/1.1",
                f"Host: {origin}",
                "Connection: Upgrade",
                "Upgrade: websocket",
                "Sec-WebSocket-Version: 13",
                "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==",
            ]
            if credential:
                headers.append(f"X-Didvan-Worker: {credential}")
            conn.sendall(("\r\n".join(headers) + "\r\n\r\n").encode())
            assert conn.recv(1024).startswith(b"HTTP/1.1 403")
    print("PASS direct requests without relay authentication and wrong paths blocked")


def client(identity, direct=False):
    obj = {
        "log": {"loglevel": "warning"},
        "inbounds": [
            {
                "listen": "127.0.0.1",
                "port": 19080,
                "protocol": "socks",
                "settings": {"auth": "noauth"},
            }
        ],
        "outbounds": [
            {
                "protocol": "vless",
                "settings": {
                    "address": "127.0.0.1" if direct else "127.0.0.2",
                    "port": 443,
                    "id": identity,
                    "encryption": "none",
                },
                "streamSettings": {
                    "network": "ws",
                    "security": "tls",
                    "tlsSettings": {
                        "serverName": origin if direct else edge,
                        "alpn": ["http/1.1"],
                        "certificates": [
                            {
                                "usage": "verify",
                                "certificateFile": str(Path("ca.pem").resolve()),
                            }
                        ],
                    },
                    "wsSettings": {"host": edge, "path": "/service"},
                },
            }
        ],
    }
    Path("client.json").write_text(json.dumps(obj))
    return process([binaries / "xray", "run", "-c", "client.json"], "xray.log", 19080)


def denied():
    count = len(hits)
    try:
        assert not exchange()
    except OSError:
        pass
    assert len(hits) == count


def run():
    ca = issue("ca")
    issue("edge", parent=ca)
    issue("origin", parent=ca)
    shutil.copyfile(root / "ingress.mjs", "ingress.mjs")
    shutil.copyfile(root / "tests/lab.capnp", "lab.capnp")
    password = uuid.uuid4().hex
    core_token = uuid.uuid4().hex
    worker_token = secrets.token_hex(32)
    Path("origin.token").write_text(worker_token)
    api = "http://127.0.0.1:8888/api/v1"
    with ExitStack() as stack:
        session = stack.enter_context(requests.Session())
        session.trust_env = False

        def call(path, payload):
            result = session.post(api + path, json=payload, timeout=10)
            assert result.ok, (path, result.status_code)
            return result.json() if result.content else None

        stack.enter_context(
            process(
                [binaries / "didvan-server"],
                "panel.log",
                8888,
                DIDVAN_LISTEN="127.0.0.1:8888",
                DIDVAN_INIT_USERNAME="labadmin",
                DIDVAN_INIT_PASSWORD=password,
                DIDVAN_MASTER_KEY=uuid.uuid4().hex,
                DIDVAN_ZURVAN_BIN=str(binaries / "zurvan"),
                DIDVAN_ZURVAN_TOKEN=core_token,
                ZURVAN_WORKER_TOKEN=worker_token,
                ZURVAN_LEDGER="local.ledger",
                DIDVAN_LEASE_SECONDS="30",
            )
        )
        login = call("/auth/login", {"username": "labadmin", "password": password})
        session.headers.update({"X-CSRF-Token": login["csrf_token"]})
        for _ in range(60):
            try:
                if session.get("http://127.0.0.1:9090/health", timeout=1).ok:
                    break
            except requests.RequestException:
                pass
            time.sleep(0.1)
        inbound = call(
            "/inbounds",
            {
                "tag": "worker-lab",
                "protocol": "vless",
                "listen": "127.0.0.1",
                "port": 443,
                "share_address_strategy": "custom",
                "share_host_override": edge,
                "settings_json": "{}",
                "tls_json": json.dumps(
                    {
                        "security": "tls",
                        "enabled": True,
                        "server_name": edge,
                        "certificate_path": str(Path("origin.pem").resolve()),
                        "key_path": str(Path("origin.key").resolve()),
                    }
                ),
                "transport_json": json.dumps(
                    {"type": "worker-ws", "path": "/service", "host": edge}
                ),
                "sniff_enabled": False,
                "is_enabled": True,
                "allow_all_users": False,
            },
        )
        req = {
            "username": "worker-lab",
            "traffic_limit_bytes": 1048576,
            "lifetime_seconds": 3600,
            "reset_strategy": "no_reset",
            "ip_limit": 0,
            "inbound_ids": [inbound["id"]],
            "operation_id": str(uuid.uuid4()),
        }
        user = call("/users", req)
        assert call("/users", req)["id"] == user["id"]
        key = call("/system/api-keys", {"name": "lab", "scope": "provisioning"})[
            "raw_token"
        ]
        exposed = requests.get(
            api + "/inbounds", headers={"Authorization": "Bearer " + key}, timeout=3
        ).json()
        assert len(exposed) == 1 and json.loads(exposed[0]["transport_json"]) == {
            "type": "worker-ws"
        }
        assert exposed[0]["tls_json"] == "{}" and exposed[0]["settings_json"] == "{}"
        ordinary = call(
            "/inbounds",
            {
                "tag": "ordinary",
                "protocol": "vless",
                "listen": "127.0.0.1",
                "port": 11443,
                "settings_json": "{}",
                "tls_json": "{}",
                "transport_json": "{}",
                "sniff_enabled": False,
                "is_enabled": True,
                "allow_all_users": True,
            },
        )
        catalog = session.get(api + "/hosts", timeout=5).json()
        for ib in (inbound, ordinary):
            catalog["hosts"].append({
                "id": str(uuid.uuid4()),
                "inbound_id": ib["id"],
                "profile": {"remark": ib["tag"], "addresses": [edge]},
            })
        session.put(api + "/hosts", json=catalog, timeout=5).raise_for_status()
        sub = "http://127.0.0.1:8888/sub/" + user["sub_token"] + "?format=raw"
        links = session.get(sub, timeout=5).text.strip().splitlines()
        assert len(links) == 1
        print("PASS adding a general inbound does not expand Worker access")
        link = urlsplit(links[0])
        fields = parse_qs(link.query)
        assert (
            link.hostname == edge and link.port == 443 and link.username == user["id"]
        )
        assert fields.get("host") == [edge]
        assert fields.get("security") == ["tls"] and fields.get("type") == ["ws"]
        assert fields.get("path") == ["/service"] and fields.get("sni") == [edge]
        print("PASS Didvan generated a scoped WSS subscription, idempotent order")
        stack.enter_context(
            process(
                [workerd, "serve", "lab.capnp"], "workerd.log", 443, host="127.0.0.2"
            )
        )
        assert worker_token not in link.geturl()
        check_direct(worker_token)
        with client(user["id"], direct=True):
            denied()
        print("PASS valid user cannot open the origin directly")
        with client(user["id"]):
            assert exchange()
            until = time.monotonic() + 25
            while time.monotonic() < until:
                snap = requests.get(
                    "http://127.0.0.1:9090/api/v1/stats/snapshot",
                    headers={"Authorization": "Bearer " + core_token},
                    timeout=2,
                ).json()
                row = next(
                    item
                    for item in snap["users"]
                    if item["name"].startswith(user["id"] + "/")
                )
                users = session.get(api + "/users", timeout=2).json()
                usage = next(
                    item["traffic_used_bytes"]
                    for item in users
                    if item["id"] == user["id"]
                )
                if (row["bytes_up"], row["bytes_down"], row["unsettled"], usage) == (
                    65536,
                    65536,
                    0,
                    131072,
                ):
                    break
                time.sleep(0.2)
            else:
                raise AssertionError("usage did not settle on both services")
            print("PASS exact per-user metering at core and panel")
            print(
                "PASS Xray over workerd to zurvan, 65536 verified bytes each direction"
            )
            call("/users/bulk", {"ids": [user["id"]], "action": "disable"})
            denied()
            print("PASS disabled user rejected at the core")
        with client(str(uuid.uuid4())):
            denied()
        print("PASS invalid user never reached destination")
        limited = call(
            "/users",
            dict(
                req,
                username="finite",
                operation_id=str(uuid.uuid4()),
                traffic_limit_bytes=131072,
            ),
        )
        with client(limited["id"]):
            assert exchange()
            until = time.monotonic() + 25
            while time.monotonic() < until:
                users = session.get(api + "/users", timeout=2).json()
                row = next(item for item in users if item["id"] == limited["id"])
                if row["traffic_used_bytes"] == 131072:
                    break
                time.sleep(0.2)
            else:
                raise AssertionError("finite quota did not settle")
            denied()
        print("PASS exhausted Worker quota prevents a second admission")


with (
    tempfile.TemporaryDirectory() as temp,
    socketserver.ThreadingTCPServer(("127.0.0.1", 18787), Echo) as echo,
):
    echo.daemon_threads = True
    threading.Thread(target=echo.serve_forever, daemon=True).start()
    os.chdir(temp)
    try:
        run()
    finally:
        echo.shutdown()
