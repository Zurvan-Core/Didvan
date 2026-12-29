#!/usr/bin/python3 -I
import argparse
import contextlib
import fcntl
import getpass
import hashlib
import json
import os
import platform
import pwd
import re
import secrets
import shutil
import socket
import sqlite3
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.request
from pathlib import Path

BASE = "https://github.com/Zurvan-Core"
ARCHIVE = "didvan-managed-linux-x86_64.tar.gz"
BOOT = "didvan-install.py"
MANIFEST = "manifest.json"
SIGNATURE = "manifest.sig"
TUNNEL = "tht-install.sh"
TUNNEL_HASH = "3f46862d2987cb4bc574256ea526ef35ad74bb407637ec520d1e24a15b4198e1"
BINS = (
    "didvan-server",
    "didvan-agent",
    "didvan-backup",
    "didvan-migrate",
    "zurvan",
    "zurvan-reality",
    "edge.sh",
)
FILES = (*BINS, "REALITY-NOTICES", "LICENSE", "pair.json")
ROLES = {"panel": "didvan-server", "edge": "edge.sh", "core": "zurvan"}
UNIT = "didvan-stack.service"
USER = "didvan-stack"


def require(ok, message):
    if not ok:
        raise ValueError(message)


def version(tag):
    require(
        re.fullmatch(r"v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)", tag, re.ASCII),
        "Specify a stable tag such as v1.2.3",
    )
    return tuple(map(int, tag[1:].split(".")))


def digest(path):
    h = hashlib.sha256()
    with path.open("rb") as source:
        for part in iter(lambda: source.read(1048576), b""):
            h.update(part)
    return h.hexdigest()


def write(path, text, mode=0o600):
    temp = path.with_name("." + path.name + ".tmp")
    temp.write_text(text)
    temp.chmod(mode)
    temp.replace(path)


def obtain(directory, url, name, dest, limit):
    if directory:
        path = directory / name
        require(path.is_file() and not path.is_symlink(), f"Missing regular file {name}")
        source = path.open("rb")
    else:
        source = urllib.request.urlopen(url + "/" + name, timeout=60)
    with source, dest.open("xb") as output:
        if not directory:
            require(source.geturl().startswith("https://"), "Unexpected redirect")
        for part in iter(lambda: source.read(1048576), b""):
            limit -= len(part)
            require(limit >= 0, f"Oversized {name}")
            output.write(part)


def check_pair(pair):
    require(
        set(pair) == {"didvan", "zurvan", "platform"}
        and pair["platform"] == "linux-x86_64"
        and all(re.fullmatch("[a-f0-9]{40}", pair[k]) for k in ("didvan", "zurvan")),
        "Invalid release pair",
    )


def unpack(archive, stage, pair):
    seen = set()
    remaining = 1024**3
    with tarfile.open(archive, "r|gz") as stream:
        for entry in stream:
            name = entry.name
            remaining -= entry.size
            require(
                name in FILES
                and name not in seen
                and entry.isreg()
                and entry.size > 0
                and remaining >= 0,
                "Unexpected archive entry",
            )
            with stream.extractfile(entry) as src, (stage / name).open("xb") as out:
                shutil.copyfileobj(src, out)
            (stage / name).chmod(0o755 if name in BINS else 0o644)
            seen.add(name)
    require(seen == set(FILES), "Incomplete managed package")
    require(json.loads((stage / "pair.json").read_bytes()) == pair, "Mismatched revisions")


def verify_signature(key, folder):
    subprocess.run(
        [
            "openssl",
            "dgst",
            "-sha256",
            "-verify",
            key,
            "-signature",
            folder / SIGNATURE,
            folder / MANIFEST,
        ],
        check=True,
        stdout=subprocess.DEVNULL,
    )
    manifest = json.loads((folder / MANIFEST).read_bytes())
    require(manifest["format"] == 1, "Unknown manifest")
    check_pair(manifest["pair"])
    version(manifest["tag"])
    return manifest


def prepare(tag, offline, key, folder):
    version(tag)
    url = f"{BASE}/Didvan/releases/download/{tag}"
    for name in (MANIFEST, SIGNATURE):
        obtain(offline, url, name, folder / name, 16384)
    manifest = verify_signature(key, folder)
    require(manifest["tag"] == tag, "Signed version mismatch")
    for name in (ARCHIVE, BOOT):
        obtain(offline, url, name, folder / name, 512 * 1024**2)
        require(digest(folder / name) == manifest["sha256"][name], f"Bad checksum for {name}")
    unpack(folder / ARCHIVE, folder, manifest["pair"])
    (folder / ARCHIVE).unlink()
    (folder / BOOT).chmod(0o755)
    verify_files(folder, manifest)


def verify_files(folder, manifest):
    for name in (*FILES, BOOT):
        expected = manifest["sha256"][name]
        file = folder / name
        require(
            not file.is_symlink() and file.is_file() and digest(file) == expected,
            f"Corrupt installed file {name}",
        )


def configure(role, state, current, values):
    env = {"ZURVAN_LEDGER": str(state / "ledger" / "core.ledger")}
    token = values.get("DIDVAN_ZURVAN_TOKEN") or secrets.token_hex(32)
    require(re.fullmatch("[a-fA-F0-9]{64}", token), "Expected a 64 digit hex core token")
    data = state / "data"
    if role == "core":
        config = f'''[api]
secret = "{token}"
rest_listen = "127.0.0.1:9090"
require_ledger = true
[[outbounds]]
tag = "direct"
type = "direct"
[route]
final = "direct"
'''
        write(data / "zurvan.toml", config)
    else:
        env["DIDVAN_ZURVAN_TOKEN"] = token
    if role == "panel":
        env.update(
            DIDVAN_LISTEN="127.0.0.1:8443",
            DIDVAN_DATABASE_URL=f"sqlite://{data}/didvan.db",
            DIDVAN_ZURVAN_BIN=str(current / "zurvan"),
            DIDVAN_ZURVAN_CONFIG=str(data / "zurvan.toml"),
            DIDVAN_MASTER_KEY=values.get("DIDVAN_MASTER_KEY") or secrets.token_hex(32),
            DIDVAN_INIT_USERNAME=values.get("DIDVAN_INIT_USERNAME") or "admin",
            DIDVAN_INIT_PASSWORD=values.get("DIDVAN_INIT_PASSWORD") or secrets.token_urlsafe(24),
        )
        require(
            len(env["DIDVAN_MASTER_KEY"]) >= 32 and len(env["DIDVAN_INIT_PASSWORD"]) >= 12,
            "Master key or initial password too short",
        )
    if role == "edge":
        for name in ("DIDVAN_CONTROLLER_URL", "DIDVAN_NODE_NAME", "DIDVAN_API_KEY"):
            value = values.get(name)
            if not value and sys.stdin.isatty():
                value = (getpass.getpass if name == "DIDVAN_API_KEY" else input)(name + " ")
            require(value, f"Set {name} for edge enrollment")
            env[name] = value
        require(
            all(
                re.fullmatch(r"(https://[a-zA-Z0-9.-]+|http://127\.0\.0\.1)(:[0-9]+)?(/[\w./-]*)?", url)
                for url in env["DIDVAN_CONTROLLER_URL"].split(",")
            ),
            "Use HTTPS controllers",
        )
        env.update(DIDVAN_EDGE_READINESS="1", DIDVAN_EDGE_LOCAL_ONLY="1", DIDVAN_HEARTBEAT_SECS="5")
    for key, value in env.items():
        require(re.fullmatch(r"[a-zA-Z0-9_./:@=,+%-]+", value), f"Unsupported characters in {key}")
    return "".join(f"{k}={v}\n" for k, v in env.items())


def ports_for(role):
    return {"panel": (8443, 9090), "edge": (19090, 9090), "core": (9090,)}[role]


def available(role):
    for port in ports_for(role):
        with socket.socket() as sock:
            sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            sock.bind(("127.0.0.1", port))


def probe(role, seconds=45):
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    deadline = time.monotonic() + seconds
    while True:
        try:
            for port in ports_for(role):
                url = f"http://127.0.0.1:{port}/health"
                with opener.open(url, timeout=2) as response:
                    require(response.status == 200 and response.geturl() == url, "Health check failed")
            return
        except OSError:
            if time.monotonic() >= deadline:
                raise ValueError(f"{role} readiness timed out on port {port}") from None
            time.sleep(1)


def tree_hash(root):
    hashes = {}
    for path in sorted(root.rglob("*")):
        require(not path.is_symlink() and (path.is_dir() or path.is_file()), "Unsafe state entry")
        if path.is_file():
            hashes[str(path.relative_to(root))] = digest(path)
    return hashes


def schema(data):
    db = data / "didvan.db"
    if not db.exists():
        return []
    require(db.is_file() and not db.is_symlink(), "Unsafe database")
    with contextlib.closing(sqlite3.connect(db.as_uri() + "?mode=ro", uri=True)) as conn:
        require(conn.execute("PRAGMA quick_check").fetchone() == ("ok",), "Invalid database")
        return [
            list(row)
            for row in conn.execute(
                "SELECT version, success, hex(checksum) FROM _sqlx_migrations ORDER BY version"
            )
        ]


def unit_text(role):
    cmd = "/opt/didvan-stack/current/" + ROLES[role]
    if role == "core":
        cmd += " run -c zurvan.toml"
    return f"""[Unit]
Description=Didvan managed {role}
After=network-online.target
Wants=network-online.target

[Service]
User={USER}
WorkingDirectory=/var/lib/didvan-stack/data
EnvironmentFile=/etc/didvan-stack/service.env
Environment=PATH=/opt/didvan-stack/current:/usr/bin:/bin
ExecStart={cmd}
UMask=0077
Restart=always
RestartSec=3
LimitNOFILE=1048576
NoNewPrivileges=yes
PrivateTmp=yes
ProtectSystem=strict
ProtectHome=yes
ReadWritePaths=/var/lib/didvan-stack/data /var/lib/didvan-stack/ledger
CapabilityBoundingSet=CAP_NET_BIND_SERVICE
AmbientCapabilities=CAP_NET_BIND_SERVICE

[Install]
WantedBy=multi-user.target
"""


class Stack:
    def __init__(self, root=Path("/")):
        self.base = root / "opt/didvan-stack"
        self.current = self.base / "current"
        self.state = root / "var/lib/didvan-stack"
        self.config = root / "etc/didvan-stack"
        self.key = self.config / "release.pem"
        self.env = self.config / "service.env"
        self.unit = root / "etc/systemd/system" / UNIT
        self.cli = root / "usr/local/bin/didvan-stack"
        self.backups = root / "var/backups/didvan-stack"
        self.rolefile = self.config / "role"

    @property
    def role(self):
        role = self.rolefile.read_text().strip()
        require(role in ROLES, "Invalid local role")
        return role

    def ctl(self, *args):
        subprocess.run(["systemctl", *args], check=True)

    def owner(self, path):
        try:
            user = pwd.getpwnam(USER)
        except KeyError:
            subprocess.run(
                [
                    "useradd",
                    "--system",
                    "--no-create-home",
                    "--home-dir",
                    "/nonexistent",
                    "--shell",
                    "/usr/sbin/nologin",
                    USER,
                ],
                check=True,
            )
            user = pwd.getpwnam(USER)
        require(
            user.pw_uid != 0 and user.pw_shell.endswith(("/nologin", "/false")),
            "Expected a dedicated system account",
        )
        for item in [path, *path.rglob("*")]:
            os.chown(item, user.pw_uid, user.pw_gid, follow_symlinks=False)

    def switch(self, tag):
        version(tag)
        tmp = self.base / ".next"
        tmp.unlink(missing_ok=True)
        tmp.symlink_to(tag)
        tmp.replace(self.current)

    def verify(self, tag):
        version(tag)
        folder = self.base / tag
        manifest = verify_signature(self.key, folder)
        require(manifest["tag"] == tag, "Version mismatch")
        verify_files(folder, manifest)
        return manifest

    def stage(self, tag, offline, key):
        version(tag)
        self.base.mkdir(parents=True, exist_ok=True)
        self.base.chmod(0o755)
        with tempfile.TemporaryDirectory(dir=self.base) as tmp:
            stage = Path(tmp)
            prepare(tag, offline, key, stage)
            if (self.base / tag).exists():
                require(tree_hash(stage) == tree_hash(self.base / tag), "Release tag was reused")
            else:
                stage.chmod(0o755)
                stage.rename(self.base / tag)

    def ready(self):
        self.ctl("is-active", "--quiet", UNIT)
        probe(self.role)
        self.ctl("is-active", "--quiet", UNIT)

    def start(self):
        self.ctl("start", UNIT)
        self.ready()

    def install(self, role, tag, offline, key, values):
        require(
            not any(
                p.exists() or p.is_symlink()
                for p in (self.config, self.state, self.current, self.cli, self.unit)
            ),
            "Installation exists. Use update or resume",
        )
        require(key and key.is_file(), "Supply an independently trusted --key")
        with tempfile.TemporaryDirectory() as scratch:
            trusted = Path(scratch) / "key.pem"
            write(trusted, key.read_text())
            self.stage(tag, offline, trusted)
            trusted_key = trusted.read_text()
        self.state.parent.mkdir(parents=True, exist_ok=True)
        self.config.parent.mkdir(parents=True, exist_ok=True)
        self.cli.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=self.state.parent) as stage:
            state = Path(stage)
            for name in ("data", "ledger"):
                (state / name).mkdir()
            env = configure(role, state, self.current, values).replace(str(state), str(self.state))
            for name in ("data", "ledger"):
                self.owner(state / name)
            state.chmod(0o711)
            state.rename(self.state)
        self.config.mkdir(mode=0o700)
        write(self.key, trusted_key)
        write(self.rolefile, role)
        write(self.env, env)
        self.switch(tag)
        self.resume()
        if role == "panel":
            print("Panel on http://127.0.0.1:8443 . Initial login stored in", self.env)

    def resume(self):
        require(not (self.config / "recovery").exists(), "Reconcile the database before restore")
        self.verify(os.readlink(self.current))
        require(
            not self.cli.is_symlink() or self.cli.readlink() == self.current / BOOT,
            "Another CLI owns the command",
        )
        if not self.cli.is_symlink():
            self.cli.symlink_to(self.current / BOOT)
        require(
            not self.unit.exists() or self.unit.read_text() == unit_text(self.role),
            "Refusing to overwrite an edited unit",
        )
        write(self.unit, unit_text(self.role), 0o644)
        self.ctl("daemon-reload")
        try:
            self.start()
            self.ctl("enable", UNIT)
        except BaseException:
            self.ctl("stop", UNIT)
            raise

    def snapshot(self, rescue=False):
        self.backups.mkdir(parents=True, exist_ok=True, mode=0o700)
        self.backups.chmod(0o700)
        stamp = time.strftime("%Y%m%d-%H%M%S") + "-" + secrets.token_hex(4)
        with tempfile.TemporaryDirectory(dir=self.backups) as tmp:
            folder = Path(tmp)
            try:
                migrations = schema(self.state / "data")
            except (sqlite3.Error, ValueError, OSError):
                if not rescue:
                    raise
                migrations = None
            info = {
                "tag": os.readlink(self.current),
                "role": self.role,
                "schema": migrations,
            }
            for name, source in (("state", self.state), ("config", self.config)):
                expected = tree_hash(source)
                shutil.copytree(source, folder / name, symlinks=True)
                require(tree_hash(folder / name) == expected, "Snapshot copy mismatch")
            write(folder / "meta.json", json.dumps(info))
            write(folder / "checksums.json", json.dumps(tree_hash(folder)))
            folder.rename(self.backups / stamp)
        print("Saved private backup", stamp)
        return stamp

    def inspect_backup(self, stamp):
        require(re.fullmatch(r"[0-9]{8}-[0-9]{6}-[0-9a-f]{8}", stamp), "Invalid backup ID")
        folder = self.backups / stamp
        actual = tree_hash(folder)
        actual.pop("checksums.json")
        require(actual == json.loads((folder / "checksums.json").read_bytes()), "Damaged backup")
        info = json.loads((folder / "meta.json").read_bytes())
        require(
            info["role"] == self.role
            and (folder / "config/release.pem").read_bytes() == self.key.read_bytes(),
            "Wrong backup identity",
        )
        self.verify(info["tag"])
        return info

    def restore_data(self, stamp):
        folder = self.backups / stamp
        with tempfile.TemporaryDirectory(dir=self.state) as tmp:
            staged = Path(tmp) / "data"
            shutil.copytree(folder / "state/data", staged)
            self.owner(staged)
            old = Path(tmp) / "old"
            (self.state / "data").rename(old)
            try:
                staged.rename(self.state / "data")
            except BaseException:
                old.rename(self.state / "data")
                raise
        write(self.env, (folder / "config/service.env").read_text())

    def change(self, action, tag=None, offline=None, stamp=None):
        recovery = self.config / "recovery"
        pending = recovery.exists()
        require(not pending or action == "restore", "Recovery needed. Use restore after reconciliation")
        active = os.readlink(self.current)
        self.verify(active)
        if action == "update":
            require(version(tag) > version(active), "Use a newer version")
            self.stage(tag, offline, self.key)
        if action in ("restore", "rollback"):
            stamp = stamp or (self.config / "previous").read_text()
            info = self.inspect_backup(stamp)
            require(info["schema"] is not None, "Rescue copy requires manual database repair")
            tag = info["tag"]
        self.ctl("stop", UNIT)
        try:
            if action == "rollback":
                require(
                    schema(self.state / "data") == info["schema"],
                    "Database schema changed. Reconcile usage before an explicit restore",
                )
            saved = self.snapshot(rescue=action == "restore")
        except BaseException:
            if not pending:
                self.start()
            raise
        if action == "backup":
            self.start()
            return
        try:
            if action == "restore":
                self.restore_data(stamp)
            self.switch(tag)
            self.start()
            if json.loads((self.backups / saved / "meta.json").read_bytes())["schema"] is not None:
                write(self.config / "previous", saved)
            else:
                (self.config / "previous").unlink(missing_ok=True)
            if pending:
                self.ctl("enable", UNIT)
                recovery.unlink()
        except BaseException:
            self.ctl("stop", UNIT)
            before = self.inspect_backup(saved)
            if action == "restore":
                self.restore_data(saved)
                if before["schema"] is None:
                    self.switch(active)
                    write(recovery, saved)
                    self.ctl("disable", UNIT)
                    raise ValueError("Database needs repair. Service disabled")
            else:
                try:
                    compatible = schema(self.state / "data") == before["schema"]
                except (sqlite3.Error, ValueError, OSError):
                    compatible = False
                if not compatible:
                    write(recovery, saved)
                    self.ctl("disable", UNIT)
                    raise ValueError(f"Schema changed. Service stopped. Recovery backup {saved}")
            self.switch(active)
            if not pending:
                self.start()
            raise

    def uninstall(self):
        require(
            self.unit.read_text() == unit_text(self.role) and self.cli.readlink() == self.current / BOOT,
            "Unexpected installation",
        )
        require(not (self.config / "recovery").exists(), "Resolve recovery before uninstall")
        self.ctl("disable", "--now", UNIT)
        self.unit.unlink()
        self.cli.unlink()
        self.ctl("daemon-reload")
        print(
            "Removed service and CLI. Retained data, credentials, backups and release cache for resume"
        )


def tunnel(offline):
    with tempfile.TemporaryDirectory() as tmp:
        script = Path(tmp) / TUNNEL
        obtain(offline, BASE + "/thehole-tunnel/releases/download/v0.7.0", TUNNEL, script, 32 * 1024**2)
        require(digest(script) == TUNNEL_HASH, "Invalid tunnel installer")
        subprocess.run(
            ["bash", script], env={"PATH": "/usr/local/bin:/usr/bin:/bin", "HOME": "/root"}, check=True
        )


def main():
    actions = [
        *ROLES,
        "tunnel",
        "update",
        "backup",
        "restore",
        "rollback",
        "doctor",
        "uninstall",
        "resume",
        "verify",
    ]
    parser = argparse.ArgumentParser(description="Manage signed Didvan and Zurvan releases")
    parser.add_argument("action", choices=actions, nargs="?")
    parser.add_argument("--version", metavar="TAG")
    parser.add_argument("--key", type=Path)
    parser.add_argument("--offline", type=Path)
    parser.add_argument("--backup", metavar="ID")
    parser.add_argument("--yes", action="store_true")
    parser.add_argument("--accept-data-loss", action="store_true")
    args = parser.parse_args()
    os.umask(0o077)
    require(platform.system() == "Linux" and platform.machine() == "x86_64", "Requires Linux x86_64")
    action = args.action
    if not action:
        require(sys.stdin.isatty(), "Specify an action")
        for i, entry in enumerate(actions, 1):
            print(f"{i:2}. {entry.title()}")
        choice = int(input("Select an action or 0 to exit "))
        if not choice:
            return
        require(1 <= choice <= len(actions), "Invalid selection")
        action = actions[choice - 1]
    stack = Stack()
    if action in (*ROLES, "update", "verify"):
        if not args.version and sys.stdin.isatty():
            args.version = input("Stable release tag ")
        version(args.version or "")
        if action != "update" and not args.key and sys.stdin.isatty():
            args.key = Path(input("Trusted public key path "))
    if action == "verify":
        require(args.key, "Supply --key")
        with tempfile.TemporaryDirectory() as folder:
            prepare(args.version, args.offline, args.key, Path(folder))
            print((Path(folder) / "pair.json").read_text())
        return
    require(os.geteuid() == 0, "Run system changes as root")
    with open("/run/didvan-stack.lock", "w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        if action == "tunnel":
            return tunnel(args.offline)
        require(Path("/run/systemd/system").exists(), "Requires systemd")
        if action in ROLES:
            require(
                not any(
                    Path(p).exists()
                    for p in (
                        "/etc/didvan",
                        "/var/lib/didvan",
                        "/etc/systemd/system/didvan.service",
                        "/etc/systemd/system/zurvan.service",
                        "/etc/systemd/system/didvan-agent.service",
                    )
                ),
                "Legacy installation. Migrate offline",
            )
            available(action)
            return stack.install(action, args.version, args.offline, args.key, os.environ)
        if action == "doctor":
            pair = stack.verify(os.readlink(stack.current))
            print(stack.role, pair["tag"], pair["pair"])
            stack.ready()
            print("Service healthy")
            return
        if action == "resume":
            return stack.resume()
        if action in ("restore", "uninstall", "rollback") and not args.yes:
            require(sys.stdin.isatty() and input(f"Type {action} to confirm ") == action, "Cancelled")
        if action == "uninstall":
            return stack.uninstall()
        if action == "restore":
            if sys.stdin.isatty() and not args.backup:
                args.backup = input("Backup ID ")
            require(
                args.backup
                and (
                    args.accept_data_loss
                    or (
                        sys.stdin.isatty()
                        and input("Keep the live ledger and replace the database? Type RESTORE ")
                        == "RESTORE"
                    )
                ),
                "Restore needs --backup ID and --accept-data-loss",
            )
        stack.change(action, args.version, args.offline, args.backup)


if __name__ == "__main__":
    try:
        main()
    except (
        ValueError,
        KeyError,
        TypeError,
        OSError,
        sqlite3.Error,
        tarfile.TarError,
        subprocess.CalledProcessError,
        EOFError,
    ) as exc:
        sys.exit(f"Installation failed. {exc}")
