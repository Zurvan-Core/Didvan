import json
import os
import signal
import socket
import subprocess
import time
from pathlib import Path
from urllib.parse import parse_qs, urlsplit

import requests


def run(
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
    token,
    bin_dir,
    publish,
):
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "5",
            "-subj",
            "/CN=LabRoot" if os.getenv("DIDVAN_SPLIT_TLS") else "/CN=localhost",
            "-addext",
            "subjectAltName=DNS:localhost",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
            "-addext",
            "keyUsage=critical,keyCertSign,cRLSign,digitalSignature",
            "-addext",
            "subjectKeyIdentifier=hash",
            "-keyout",
            "lab.key",
            "-out",
            "lab.crt",
        ],
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    import socketserver
    import ssl
    import threading

    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.minimum_version = ssl.TLSVersion.TLSv1_3
    ctx.load_cert_chain("lab.crt", "lab.key")
    ctx.set_alpn_protocols(["h2", "http/1.1"])

    class TestTLS(socketserver.BaseRequestHandler):
        def handle(self):
            try:
                self.request.settimeout(8)
                with self.server.context.wrap_socket(
                    self.request, server_side=True
                ) as sock:
                    sock.recv(16384)
            except OSError:
                pass

    server = socketserver.ThreadingTCPServer(("127.0.0.1", 18443), TestTLS)
    server.context = ctx
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()

    def listening(port):
        with socket.create_connection(("127.0.0.1", port), timeout=1):
            return True

    wait_for(lambda: listening(18443))

    def generate_keys():
        return dict(
            x.split(":", 1)
            for x in subprocess.check_output([core, "keygen", "x25519"], text=True)
            .replace(" ", "")
            .splitlines()
            if ":" in x
        )

    keys = generate_keys()
    tls = {
        "security": "reality",
        "enabled": True,
        "dest": "127.0.0.1:18443",
        "server_names": ["localhost", "other.invalid"],
        "short_ids": ["aabbccdd"],
        "private_key": keys["x25519_private"],
        "fingerprint": "chrome",
    }
    inbound = {
        "protocol": "vless",
        "tag": "reality",
        "listen": "127.0.0.1",
        "port": 19443,
        "share_address_strategy": "custom",
        "share_host_override": "127.0.0.1",
        "settings_json": "{}",
        "transport_json": "{}",
        "sniff_enabled": False,
        "is_enabled": True,
        "allow_all_users": False,
    }
    split = os.getenv("DIDVAN_SPLIT")
    if split:
        v6 = os.getenv("DIDVAN_SPLIT_IPV6") == "1"
        upload, download = ("fd00::1", "fd00::2") if v6 else ("127.0.0.1", "127.0.0.2")
        if v6:
            for address in (upload, download):
                subprocess.run(
                    ["ip", "-6", "addr", "add", address + "/128", "dev", "lo", "nodad"],
                    check=True,
                )
        transport = {
            "type": "xhttp",
            "path": "/lab",
            "mode": split,
            "download_settings": {"server": download, "server_name": "localhost"},
        }
        inbound.update(
            listen="::" if v6 else "0.0.0.0",
            share_host_override=upload,
            transport_json=json.dumps(transport),
        )
        for bad in (
            dict(transport, mode="stream-one"),
            dict(transport, download_settings={"server": upload}),
            dict(
                transport,
                download_settings={
                    "server": download,
                    "server_name": "unknown.invalid",
                },
            ),
        ):
            call(
                "/inbounds",
                dict(inbound, transport_json=json.dumps(bad), tls_json=json.dumps(tls)),
                400,
            )
    for wrong in [
        {"public_key": "other"},
        {"short_ids": ["abc"]},
        {"enabled": False},
        {"server_names": []},
    ]:
        call("/inbounds", dict(inbound, tls_json=json.dumps({**tls, **wrong})), 400)

    def issue_certificate(prefix, name):
        Path(f"{prefix}.ext").write_text(
            f"authorityKeyIdentifier=keyid:always\nbasicConstraints=CA:FALSE\nsubjectAltName=DNS:{name}\nextendedKeyUsage=serverAuth\n"
        )
        subprocess.run(
            [
                "openssl",
                "req",
                "-new",
                "-newkey",
                "rsa:2048",
                "-nodes",
                "-subj",
                f"/CN={name}",
                "-keyout",
                f"{prefix}.key",
                "-out",
                f"{prefix}.csr",
            ],
            check=True,
            stderr=subprocess.DEVNULL,
        )
        subprocess.run(
            [
                "openssl",
                "x509",
                "-req",
                "-in",
                f"{prefix}.csr",
                "-CA",
                "lab.crt",
                "-CAkey",
                "lab.key",
                "-CAcreateserial",
                "-days",
                "2",
                "-extfile",
                f"{prefix}.ext",
                "-out",
                f"{prefix}.crt",
            ],
            check=True,
        )
        return {
            "security": "tls",
            "enabled": True,
            "server_name": name,
            "alpn": ["h2"],
            "certificate_path": str(Path(f"{prefix}.crt").resolve()),
            "key_path": str(Path(f"{prefix}.key").resolve()),
        }

    split_tls = split and os.getenv("DIDVAN_SPLIT_TLS")
    if split_tls:
        tls = issue_certificate("leaf", "localhost")
        for wrong in (
            {"certificate_path": ""},
            {"allow_insecure": True},
            {"alpn": ["http/1.1"]},
            {"server_name": "*"},
        ):
            call("/inbounds", dict(inbound, tls_json=json.dumps({**tls, **wrong})), 400)
    paired = split and os.getenv("DIDVAN_SPLIT_NODES") == "1"
    remote = paired and os.getenv("DIDVAN_SPLIT_REMOTE") == "1"
    independent = os.getenv("DIDVAN_SPLIT_INDEPENDENT")
    dl_port = 19445 if independent else 19443
    dl_name = "down.test" if independent else "localhost"
    dl_path = "/download" if independent else "/lab"
    dl_tls = bool(split_tls) != (independent == "mixed")
    if independent:
        assert remote
        download_cert = issue_certificate("down", dl_name)
        if dl_tls:
            tls["download"] = download_cert
        else:
            down_ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            down_ctx.minimum_version = ssl.TLSVersion.TLSv1_3
            down_ctx.load_cert_chain("down.crt", "down.key")
            down_ctx.set_alpn_protocols(["h2", "http/1.1"])
            other = socketserver.ThreadingTCPServer(("127.0.0.1", 18444), TestTLS)
            other.context = down_ctx
            other.daemon_threads = True
            threading.Thread(target=other.serve_forever, daemon=True).start()
            down_keys = generate_keys()
            tls["download"] = {
                "security": "reality",
                "enabled": True,
                "dest": "127.0.0.1:18444",
                "server_names": [dl_name],
                "short_ids": ["ddccbbaa"],
                "private_key": down_keys["x25519_private"],
                "fingerprint": "chrome",
            }
        transport.update(
            host="up-host.test",
            xPaddingBytes="150-900",
            xmux={
                "maxConnections": 1,
                "cMaxReuseTimes": "64-128",
                "hMaxRequestTimes": "600-900",
                "hMaxReusableSecs": "1200-2400",
            },
        )
        transport["download_settings"].update(
            port=dl_port,
            server_name=dl_name,
            host="down-host.test",
            path=dl_path,
            xPaddingBytes="160-810",
            xmux={
                "maxConcurrency": "4-8",
                "cMaxReuseTimes": "32-64",
                "hMaxRequestTimes": "400-700",
                "hMaxReusableSecs": "900-1800",
            },
        )
    adaptive = os.getenv("DIDVAN_SPLIT_ADAPTIVE") == "1"
    if adaptive:
        assert independent
        limits = {
            "maxConcurrency": 2,
            "cMaxReuseTimes": "8-16",
            "hMaxReusableSecs": "60-180",
        }
        transport["xmux"] = transport["download_settings"]["xmux"] = "adaptive"
    owner_api = "http://127.0.0.1:9090"
    if paired:
        import uuid

        owner = next(n["id"] for n in call("/nodes") if n["is_local"])
        node = call(
            "/nodes",
            {
                "name": "downlink",
                "address": "192.0.2.2",
                "api_port": 9090,
                "tags": [],
                "country_code": "ZZ",
                "lat": 0,
                "lon": 0,
            },
            201,
        )
        if remote:
            owner = call(
                "/nodes",
                {
                    "name": "uplink",
                    "address": "192.0.2.1",
                    "api_port": 9090,
                    "tags": [],
                    "country_code": "ZZ",
                    "lat": 0,
                    "lon": 0,
                },
                201,
            )["id"]
        peer = node["id"]
        pair = {"upload": owner, "download": peer}
        for invalid in [
            dict(pair, download=owner),
            dict(pair, download=str(uuid.uuid4())),
            {"upload": owner},
        ]:
            call(
                "/inbounds",
                dict(
                    inbound,
                    transport_json=json.dumps(dict(transport, node_pair=invalid)),
                    tls_json=json.dumps(tls),
                ),
                400,
            )
        inbound.update(
            listen=upload, transport_json=json.dumps(dict(transport, node_pair=pair))
        )
    if independent:
        for bad in (
            {"allow_insecure": True},
            {"security": "none"},
            {"public_key": "mismatched"},
        ):
            invalid = dict(tls, download={**tls["download"], **bad})
            call("/inbounds", dict(inbound, tls_json=json.dumps(invalid)), 400)
    ib = call("/inbounds", dict(inbound, tls_json=json.dumps(tls)), 201)
    if independent:
        call(
            "/inbounds",
            dict(
                inbound,
                port=dl_port,
                tag="conflict",
                transport_json="{}",
                tls_json="{}",
            ),
            409,
        )
    publish(ib, address=inbound["share_host_override"])
    bot = call(
        "/system/api-keys", {"name": "orders-test", "scope": "provisioning"}, 201
    )["raw_token"]
    listing = requests.get(
        api + "/inbounds", headers={"Authorization": "Bearer " + bot}, timeout=3
    )
    assert listing.ok and keys["x25519_private"] not in listing.text
    user = call(
        "/users",
        dict(
            req, username="reality-test", traffic_limit_bytes=0, inbound_ids=[ib["id"]]
        ),
        201,
    )
    sub = base + "/sub/" + user["sub_token"]

    if paired:
        assert requests.get(sub, params={"format": "raw"}, timeout=3).status_code == 503

        def start_edge(node_id, name, port):
            agent_key = call(
                "/system/api-keys",
                {"name": "edge:" + node_id, "scope": "read_only"},
                201,
            )["raw_token"]
            secret = uuid.uuid4().hex
            url = f"http://127.0.0.1:{port}"
            config = name + ".toml"
            Path(config).write_text(
                f'[api]\nsecret="{secret}"\nrest_listen="127.0.0.1:{port}"\n[[outbounds]]\ntag="direct"\ntype="direct"\n[route]\nfinal="direct"\n'
            )
            proc = start(
                [core, "run", "-c", config],
                ZURVAN_LEDGER=name + ".ledger",
                ZURVAN_EXTRA_CA_FILE=str(Path("lab.crt").resolve()),
            )
            wait_for(lambda: requests.get(url + "/health", timeout=1).ok)
            sync = start(
                [bin_dir + "/didvan-agent"],
                DIDVAN_CONTROLLER_URL=base,
                DIDVAN_NODE_NAME=name,
                DIDVAN_API_KEY=agent_key,
                DIDVAN_ZURVAN_API_URL=url,
                DIDVAN_ZURVAN_TOKEN=secret,
                DIDVAN_ZURVAN_CONFIG=config,
                DIDVAN_HEARTBEAT_SECS="5",
            )
            return url, secret, proc, sync

        edge_api, edge_token, edge, agent = start_edge(peer, "downlink", 19090)
        if remote:
            wait_for(lambda: "xhttp-pair" in Path("downlink.toml").read_text())
            assert (
                requests.get(sub, params={"format": "raw"}, timeout=3).status_code
                == 503
            )
            owner_api, token, up_core, _up_agent = start_edge(owner, "uplink", 29090)
        wait_for(lambda: requests.get(sub, params={"format": "raw"}, timeout=2).ok, 30)
        import tomllib

        downstream = tomllib.loads(Path("downlink.toml").read_text())
        route = next(ib for ib in downstream["inbounds"] if ib["tag"] == "reality")
        assert route["users"] == [] and route["transport"]["type"] == "xhttp-pair"
        assert route["transport"]["role"] == "download"
        if independent:
            uplink = Path("uplink.toml").read_text()
            downlink = Path("downlink.toml").read_text()
            assert keys["x25519_private"] not in downlink
            assert route["listen_port"] == dl_port
            assert route["transport"]["path"] == dl_path
            assert route["transport"]["peer"]["path"] == "/lab"
            assert route["transport"]["peer"]["server_port"] == 19443
            assert route["tls"]["server_name"] == dl_name
            if dl_tls:
                assert route["tls"]["certificate_path"].endswith("/down.crt")
                assert "down.key" not in uplink
            else:
                assert down_keys["x25519_private"] not in uplink + listing.text
                assert route["tls"]["reality"]["handshake_port"] == 18444
                assert route["tls"]["reality"]["short_ids"] == ["ddccbbaa"]
            if not split_tls:
                owner_tls = route["transport"]["peer"]["tls"]["reality"]
                assert owner_tls["public_key"] == keys["x25519_public"]
            print(
                "PASS independent node identities, listener ports and forwarding paths"
            )
        pair_token = route["transport"]["token"]
        assert len(pair_token) == 64 and pair_token not in listing.text
        assignments = requests.get(
            api + "/nodes/assignments",
            headers={"Authorization": "Bearer " + bot},
            timeout=3,
        ).json()
        assert [
            r["node_id"] for r in assignments["nodes"] if ib["id"] in r["inbound_ids"]
        ] == [owner]
        call("/nodes/" + peer, None, 409, "DELETE")
        print("PASS pair withheld until both independent cores confirmed policy")

    def profile(fmt):
        result = requests.get(sub, params={"format": fmt}, timeout=3)
        assert result.ok and keys["x25519_private"] not in result.text
        if independent and not dl_tls:
            assert down_keys["x25519_private"] not in result.text
        if paired:
            assert pair_token not in result.text
        if not split_tls:
            assert keys["x25519_public"] in result.text, fmt
        return result.text

    if split:
        if os.getenv("DIDVAN_OSTA_LAB"):
            root = Path(os.environ["DIDVAN_OSTA_LAB"])
            subprocess.run(
                [
                    os.environ["DIDVAN_OSTA_PYTHON"],
                    "-m",
                    "pytest",
                    "tests/test_didvan.py",
                    "-q",
                ],
                cwd=root,
                env={**os.environ, "DIDVAN_LAB_KEY": bot},
                check=True,
                timeout=90,
            )
            print("PASS sales provider lifecycle")
        record = next(row for row in listing.json() if row["id"] == ib["id"])
        assert json.loads(record["transport_json"]) == {
            "type": "xhttp",
            "split_ip": True,
            **({"upload_node_id": owner} if paired else {}),
        }
        for fmt in ("clash", "singbox"):
            assert (
                requests.get(sub, params={"format": fmt}, timeout=3).status_code == 406
            )
    for fmt in ["xray", "zurvan"] if split else ["singbox", "clash", "zurvan"]:
        profile(fmt)
    uri = urlsplit(profile("raw").strip())
    query = parse_qs(uri.query)
    assert (
        uri.username == user["id"]
        and uri.port == 19443
        and query["security"] == [tls["security"]]
    )
    if not split_tls:
        assert query["sid"] == tls["short_ids"] and "allowInsecure" not in query
    print("PASS REALITY settings and key isolation")

    def client(port, sid):
        settings = {
            "serverName": query["sni"][0],
            "fingerprint": query["fp"][0],
            "password": query["pbk"][0],
            "shortId": sid,
        }
        outbound = {
            "protocol": "vless",
            "settings": {
                "address": uri.hostname,
                "port": uri.port,
                "id": uri.username,
                "encryption": "none",
            },
            "streamSettings": {
                "network": "raw",
                "security": "reality",
                "realitySettings": settings,
            },
        }
        config = {
            "log": {"loglevel": "none"},
            "inbounds": [
                {
                    "listen": "127.0.0.1",
                    "port": port,
                    "protocol": "socks",
                    "settings": {"auth": "noauth"},
                }
            ],
            "outbounds": [outbound],
        }
        path = f"client-{port}.json"
        Path(path).write_text(json.dumps(config))
        proc = start(
            [xray, "run", "-c", path], SSL_CERT_FILE=str(Path("lab.crt").resolve())
        )
        wait_for(lambda: listening(port))
        return proc

    def connect(uid, size=32, port=19080):
        assert uid == uri.username
        sock = socket.create_connection(("127.0.0.1", port), timeout=6)
        try:
            sock.sendall(bytes([5, 1, 0]))
            assert exact(sock, 2) == bytes([5, 0])
            sock.sendall(bytes([5, 1, 0, 1, 127, 0, 0, 1]) + (18787).to_bytes(2, "big"))
            if exact(sock, 10)[1] != 0:
                raise ConnectionRefusedError()
            data = os.urandom(size)
            sock.sendall(data)
            assert exact(sock, size) == data
            return sock
        except BaseException:
            sock.close()
            raise

    def must_reject(port):
        try:
            connect(uri.username, port=port).close()
        except OSError:
            return
        raise AssertionError("unexpected data transfer")

    if split:
        from concurrent.futures import ThreadPoolExecutor

        extra = json.loads(query["extra"][0])
        doc = json.loads(profile("xray"))
        stream = doc["outbounds"][0]["streamSettings"]
        assert extra["downloadSettings"] == stream["xhttpSettings"]["downloadSettings"]
        assert extra["downloadSettings"]["address"] == download
        if independent:
            down = extra["downloadSettings"]
            assert (
                down["port"] == dl_port
                and down["security"] == tls["download"]["security"]
            )
            for got in (stream["xhttpSettings"], extra):
                assert got["xmux"] == (limits if adaptive else transport["xmux"])
                assert got["xPaddingBytes"] == "150-900"
            assert down["xhttpSettings"]["xmux"] == (
                limits if adaptive else transport["download_settings"]["xmux"]
            )
            for field in ("path", "host", "xPaddingBytes"):
                assert (
                    down["xhttpSettings"][field]
                    == transport["download_settings"][field]
                )
            assert down[down["security"] + "Settings"]["serverName"] == dl_name
            if not dl_tls:
                assert down_keys["x25519_public"] in json.dumps(down)
                assert down["realitySettings"]["shortId"] == "ddccbbaa"
        if split_tls or dl_tls:
            for endpoint in [stream, extra["downloadSettings"]]:
                if endpoint["security"] != "tls":
                    continue
                endpoint["tlsSettings"]["certificates"] = [
                    {
                        "usage": "verify",
                        "certificateFile": str(Path("lab.crt").resolve()),
                    }
                ]
            stream["xhttpSettings"]["downloadSettings"] = extra["downloadSettings"]
        Path("split.json").write_text(json.dumps(doc))
        import tomllib

        native = profile("zurvan")
        outbound = tomllib.loads(native)["outbounds"][0]
        up_settings = outbound["transport"]
        down_settings = up_settings["download_settings"]
        assert up_settings["host"] == ("up-host.test" if independent else "localhost")
        assert down_settings["host"] == (
            "down-host.test" if independent else "localhost"
        )
        if independent:
            assert (
                down_settings["path"] == dl_path
                and down_settings["server_port"] == dl_port
            )
            assert down_settings["tls"]["server_name"] == dl_name
            assert up_settings["x_padding_bytes"] == "150-900"
            assert down_settings["x_padding_bytes"] == "160-810"
            if adaptive:
                assert up_settings["xmux"] == down_settings["xmux"] == {
                    "max_concurrency": 2,
                    "c_max_reuse_times": "8-16",
                    "h_max_reusable_secs": "60-180",
                }
            else:
                assert up_settings["xmux"]["c_max_reuse_times"] == "64-128"
                assert down_settings["xmux"]["max_concurrency"] == "4-8"
            print("PASS independent RAW, Xray and native settings")
        assert uri.hostname == upload
        Path("native.toml").write_text(native)
        subprocess.run([core, "check", "-c", "native.toml"], check=True)
        if dl_tls:
            ctx = ssl.create_default_context(cafile="lab.crt")
            ctx.set_alpn_protocols(["h2"])
            with (
                socket.create_connection((download, dl_port), timeout=4) as raw,
                ctx.wrap_socket(raw, server_hostname=dl_name) as peer,
            ):
                assert peer.selected_alpn_protocol() == "h2"
        if paired and split_tls and dl_tls:
            for address, method, code in [
                (upload, "GET", "403"),
                (download, "POST", "405"),
                (download, "GET", "405"),
            ]:
                target = "[" + address + "]" if v6 else address
                name, port, path = (
                    (dl_name, dl_port, dl_path)
                    if address == download
                    else ("localhost", 19443, "/lab")
                )
                status = subprocess.check_output(
                    [
                        "curl",
                        "-q",
                        "--noproxy",
                        "*",
                        "--http2",
                        "--max-time",
                        "4",
                        "--silent",
                        "--show-error",
                        "--cacert",
                        "lab.crt",
                        "--resolve",
                        f"{name}:{port}:{target}",
                        "-X",
                        method,
                        "-H",
                        "x-zurvan-pair: " + "a" * 64,
                        "-o",
                        "/dev/null",
                        "-w",
                        "%{http_code}",
                        f"https://{name}:{port}{path}/invalid",
                    ],
                    text=True,
                )
                assert status == code, (method, status)
            print("PASS wrong peer credential and invalid direction denied")
        commands = [[xray, "run", "-c", "split.json"]]
        commands.append([core, "run", "-c", "native.toml"])
        commands.append(
            [core, "run", "--uri", uri.geturl(), "--listen", "127.0.0.1:10808"]
        )
        control = json.loads(json.dumps(doc))
        del control["outbounds"][0]["streamSettings"]["xhttpSettings"][
            "downloadSettings"
        ]
        Path("single.json").write_text(json.dumps(control))
        commands.insert(0, [xray, "run", "-c", "single.json"])
        offline = json.loads(json.dumps(doc))
        offline["outbounds"][0]["streamSettings"]["xhttpSettings"]["downloadSettings"][
            "port"
        ] = 19444
        Path("offline.json").write_text(json.dumps(offline))
        primary, dl = (
            Path("native.toml")
            .read_text()
            .split("[outbounds.transport.download_settings]\n")
        )
        assert f"server_port = {dl_port}" in dl
        Path("offline.toml").write_text(
            primary
            + "[outbounds.transport.download_settings]\n"
            + dl.replace(f"server_port = {dl_port}", "server_port = 19444")
        )
        for binary, profile_file in [(xray, "offline.json"), (core, "offline.toml")]:
            proc = start(
                [binary, "run", "-c", profile_file],
                ZURVAN_EXTRA_CA_FILE=str(Path("lab.crt").resolve()),
                SSL_CERT_FILE=str(Path("lab.crt").resolve()),
            )
            wait_for(lambda: listening(10808), 6)
            must_reject(10808)
            assert proc.poll() is None
            proc.terminate()
            proc.wait(timeout=6)
        print("PASS unavailable download endpoint blocks both clients")
        expected = 0
        if os.getenv("DIDVAN_THRONE"):
            from throne_lab import start_throne

            commands.insert(1, ["Throne"])
        for argv in commands:
            if argv == ["Throne"]:
                proc, port = start_throne(uri.geturl(), extra, start, wait_for)
            else:
                port = 10808
                proc = start(
                    argv,
                    ZURVAN_EXTRA_CA_FILE=str(Path("lab.crt").resolve()),
                    SSL_CERT_FILE=str(Path("lab.crt").resolve()),
                )
            wait_for(lambda: listening(port), 6)

            def transfer(size, argv=argv, port=port):
                with connect(uri.username, size, port) as sock:
                    table = "/proc/net/tcp6" if v6 else "/proc/net/tcp"
                    rows = Path(table).read_text().splitlines()[1:]
                    dest = {row.split()[2] for row in rows if row.split()[3] == "01"}
                    up, down = (
                        (
                            "000000FD000000000000000001000000:4BF3",
                            "000000FD000000000000000002000000:4BF3",
                        )
                        if v6
                        else ("0100007F:4BF3", "0200007F:4BF3")
                    )
                    assert up in dest
                    if argv[-1] != "single.json":
                        assert down[:-4] + f"{dl_port:04X}" in dest
                    sock.sendall(b"still-open")
                    assert exact(sock, 10) == b"still-open"

            if paired and argv[-1] == "single.json":
                must_reject(10808)
                proc.terminate()
                proc.wait(timeout=6)
                print("PASS owner refuses unpaired client downloads")
                continue
            for size in (512, 65535, 65536, 65537, 262144, 1048576):
                transfer(size)
            with ThreadPoolExecutor(4) as pool:
                list(pool.map(transfer, [65536] * 8))
            print("PASS", split, argv[-1], "boundaries, 1 MiB and concurrency")
            expected += (
                sum((512, 65535, 65536, 65537, 262144, 1048576)) + 8 * 65536 + 14 * 10
            )

            attempts = int(os.getenv("DIDVAN_SPLIT_SESSIONS", "0"))
            if attempts:

                def exchange(_, port=port):
                    with connect(uri.username, 4096, port):
                        pass

                started = time.monotonic()
                with ThreadPoolExecutor(16) as pool:
                    list(pool.map(exchange, range(attempts)))
                elapsed = time.monotonic() - started
                expected += 4096 * attempts
                print(
                    f"PASS {argv[-1]} {attempts} sessions, 16 workers, {elapsed:.2f}s"
                )

            def settled(expected=expected):
                snap = requests.get(
                    owner_api + "/api/v1/stats/snapshot",
                    headers={"Authorization": "Bearer " + token},
                    timeout=2,
                ).json()
                rows = [
                    row
                    for row in snap["users"]
                    if row["name"].startswith(user["id"] + "/")
                ]
                return (
                    len(rows) == 1
                    and rows[0]["bytes_up"] == rows[0]["bytes_down"] == expected
                    and rows[0]["unsettled"] == 0
                )

            wait_for(settled, 5)
            if paired:
                snap = requests.get(
                    edge_api + "/api/v1/stats/snapshot",
                    headers={"Authorization": "Bearer " + edge_token},
                    timeout=2,
                ).json()
                assert not snap["users"]
                assert edge.poll() is None and agent.poll() is None
            if argv == commands[-1]:
                current = connect(uri.username, port=10808)
                if remote and os.getenv("DIDVAN_SPLIT_OFFLINE") == "1":
                    assert os.getenv("DIDVAN_EDGE_LEASE_SECONDS", "18") == "18"
                    panel.terminate()
                    panel.wait(timeout=6)
                    current.sendall(b"still-open")
                    assert exact(current, 10) == b"still-open"
                    transfer(65537)
                    print("PASS both nodes still transfer after controller loss")
                    current.settimeout(23)
                    try:
                        assert not current.recv(1)
                    except (BrokenPipeError, ConnectionResetError):
                        pass
                    current.close()
                    must_reject(10808)
                    assert up_core.poll() is None and edge.poll() is None
                    print("PASS lease expiry ends old and denies new sessions")
                    proc.terminate()
                    proc.wait(timeout=6)
                    return
                if remote:
                    edge.kill()
                    edge.wait(timeout=5)
                    try:
                        current.sendall(b"disconnected")
                        assert not current.recv(12)
                    except (BrokenPipeError, ConnectionResetError):
                        pass
                    current.close()
                    must_reject(10808)
                    assert up_core.poll() is None
                    edge = start(
                        [core, "run", "-c", "downlink.toml"],
                        ZURVAN_LEDGER="downlink.ledger",
                        ZURVAN_EXTRA_CA_FILE=str(Path("lab.crt").resolve()),
                    )
                    wait_for(lambda: requests.get(edge_api + "/health", timeout=1).ok)
                    wait_for(
                        lambda: (
                            requests.get(sub, params={"format": "raw"}, timeout=2).ok
                        ),
                        20,
                    )
                    current = connect(uri.username, port=10808)
                    print(
                        "PASS download process loss closes session and a new connection recovers"
                    )
                call("/users/bulk", {"ids": [uri.username], "action": "disable"}, 204)
                if remote:
                    wait_for(
                        lambda: user["id"] not in Path("uplink.toml").read_text(), 18
                    )
                try:
                    current.sendall(b"revoked")
                    assert not current.recv(7)
                except (BrokenPipeError, ConnectionResetError):
                    pass
                current.close()
                must_reject(10808)
                assert requests.get(sub, timeout=3).status_code == 404
                print("PASS exact split ledger and revocation")
            proc.terminate()
            proc.wait(timeout=6)
        return
    client(19080, query["sid"][0])
    if os.getenv("DIDVAN_SOAK_SECONDS"):
        return soak(user, "http://127.0.0.1:9090", token, connect)
    for size in (512, 65536, 262144):
        connect(uri.username, size).close()
        print("PASS Xray REALITY round trip", size)

    def children(pid):
        for task in Path(f"/proc/{pid}/task").iterdir():
            try:
                yield from map(int, (task / "children").read_text().split())
            except FileNotFoundError:
                continue

    workers = [
        pid
        for c in set(children(panel.pid))
        for pid in set(children(c))
        if Path(f"/proc/{pid}/exe").resolve().name == "zurvan-reality"
    ]
    assert len(workers) == 1
    os.kill(workers[0], signal.SIGKILL)
    time.sleep(0.25)
    connect(uri.username).close()
    print("PASS REALITY worker recovery")
    wrong = client(19081, "bbaa")
    must_reject(19081)
    wrong.terminate()
    wrong.wait(timeout=4)
    connect(uri.username).close()
    print("PASS REALITY wrong short ID rejected")
    call("/zurvan/restart", {})
    current = connect(uri.username)
    call("/users/bulk", {"ids": [uri.username], "action": "disable"}, 204)
    try:
        current.sendall(b"revoked")
        assert not current.recv(7)
    except (BrokenPipeError, ConnectionResetError):
        pass
    current.close()
    must_reject(19080)
    assert requests.get(sub, timeout=3).status_code == 404
    print("PASS REALITY restart and revocation")
