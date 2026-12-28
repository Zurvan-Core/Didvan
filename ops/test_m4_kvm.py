import argparse
import json
import os
import platform
import re
import secrets
import shutil
import socket
import struct
import subprocess
import tempfile
import threading
import time
from pathlib import Path

ROLES = ("origin", "vault", "edge1", "edge2", "recovery")
SERVERS = ("origin", "vault", "recovery")
MAX_AGE = 60
MAX_RECOVERY = 60
KERNEL = Path("/usr/lib/modules") / platform.release() / "vmlinuz"
GUEST = Path(__file__).with_name("m4_guest.py").resolve()


def run(*cmd, **kwargs):
    return subprocess.run(cmd, check=True, stdout=subprocess.PIPE, **kwargs).stdout


def initramfs(work, binaries):
    root = work / "root"
    for folder in ("dev", "proc", "sys", "run", "io", "journal", "data", "tmp", "etc", "usr/bin"):
        (root / folder).mkdir(parents=True, exist_ok=True)
    (root / "etc/hosts").write_text("127.0.0.1 localhost\n")
    (root / "etc/mtab").symlink_to("/proc/mounts")
    (root / "init").write_text("#!/usr/bin/python3\n" + GUEST.read_text())
    (root / "init").chmod(0o755)
    stdlib = Path(os.__file__).parent
    shutil.copytree(
        stdlib,
        root / stdlib.relative_to("/"),
        ignore=shutil.ignore_patterns(
            "site-packages", "__pycache__", "test", "idlelib", "ensurepip"
        ),
    )
    (root / "lib64").symlink_to("usr/lib64")
    (root / "lib").symlink_to("usr/lib")
    tools = ["python3", "mount", "ip", "insmod"]
    for tool in tools:
        shutil.copyfile(shutil.which(tool), root / "usr/bin" / tool)
        (root / "usr/bin" / tool).chmod(0o755)
    inspect = (
        [shutil.which(item) for item in tools] + list(stdlib.glob("lib-dynload/*.so")) + binaries
    )
    libraries = run("ldd", *inspect).decode()
    for path in set(re.findall(r"(/\S+) \(0x", libraries)):
        dest = root / path[1:]
        dest.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(path, dest)
        dest.chmod(0o755)
    modules = []
    for driver in ("virtio_pci", "virtio_blk", "ext4", "virtio_net", "9pnet_virtio", "9p"):
        for line in run("modprobe", "--show-depends", driver).decode().splitlines():
            if line.startswith("insmod ") and line.split()[1] not in modules:
                modules.append(line.split()[1])
    for i, module in enumerate(modules):
        (root / f"module{i:02}.ko").write_bytes(run("zstd", "-dc", module))
    image = work / "initramfs"
    with image.open("wb") as out:
        subprocess.run(
            ["cpio", "--quiet", "-o", "-H", "newc", "--owner=0:0"],
            cwd=root,
            input=run("find", ".", "-print", cwd=root),
            stdout=out,
            check=True,
        )
    return image


def certificates(work, soak_minutes=0):
    def openssl(*cmd):
        run("openssl", *cmd, cwd=work, stderr=subprocess.PIPE)

    openssl(
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-days",
        "5" if soak_minutes else "2",
        "-subj",
        "/CN=Didvan M4 lab CA",
        "-keyout",
        "ca.key",
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-addext",
        "subjectKeyIdentifier=hash",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
        "-out",
        "ca.pem",
    )
    for index, role in enumerate(ROLES):
        address = f"10.77.0.{index + 10}"
        usage = "serverAuth,clientAuth" if role in SERVERS else "serverAuth"
        (work / "ext").write_text(
            f"subjectAltName=IP:{address},IP:127.0.0.1\nsubjectKeyIdentifier=hash\nauthorityKeyIdentifier=keyid:always\nextendedKeyUsage={usage}\n"
        )
        openssl(
            "req",
            "-newkey",
            "ec",
            "-pkeyopt",
            "ec_paramgen_curve:prime256v1",
            "-nodes",
            "-subj",
            f"/CN={role}",
            "-keyout",
            f"{role}/key.pem",
            "-out",
            "csr",
        )
        openssl(
            "x509",
            "-req",
            "-in",
            "csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca.key",
            "-CAcreateserial",
            "-days",
            "4" if soak_minutes else "1",
            "-extfile",
            "ext",
            "-out",
            f"{role}/cert.pem",
        )
    for role in ROLES:
        shutil.copy(work / "ca.pem", work / role)
    for server in ("origin", "recovery"):
        for edge in ("edge1", "edge2"):
            shutil.copyfile(work / server / "cert.pem", work / edge / (server + ".pem"))


class Network:
    def __init__(self):
        self.ports = [socket.socketpair() for _ in ROLES]
        self.locks = [threading.Lock() for _ in ROLES]

    def forward(self, index):
        port = self.ports[index][0]
        try:
            while True:
                header = port.recv(4, socket.MSG_WAITALL)
                if len(header) != 4:
                    return
                (size,) = struct.unpack("!I", header)
                if not 14 <= size <= 65536:
                    return
                frame = port.recv(size, socket.MSG_WAITALL)
                if len(frame) != size:
                    return
                for target, (peer, _) in enumerate(self.ports):
                    if target != index and (frame[0] & 1 or frame[5] == target + 10):
                        try:
                            with self.locks[target]:
                                peer.sendall(header + frame)
                        except OSError:
                            pass
        except OSError:
            return

    def close(self):
        for pair in self.ports:
            for sock in pair:
                sock.close()


def launch(work, image, net, i):
    role = ROLES[i]
    path = work / role
    disk = work / f"{role}.img"
    with disk.open("wb") as out:
        out.truncate(512 * 1024 * 1024)
    run("mkfs.ext4", "-q", "-F", disk)
    peer = net.ports[i][1]
    fd = peer.fileno()
    cmd = [
        "qemu-system-x86_64",
        "-machine",
        "q35,accel=kvm",
        "-cpu",
        "host",
        "-smp",
        "2",
        "-m",
        "704",
        "-nodefaults",
        "-display",
        "none",
        "-no-reboot",
        "-serial",
        "stdio",
        "-kernel",
        KERNEL,
        "-initrd",
        image,
        "-append",
        "console=ttyS0 loglevel=5 panic=1 rdinit=/init",
        "-drive",
        f"file={disk},format=raw,if=virtio",
        "-netdev",
        f"socket,id=lan,fd={fd}",
        "-device",
        f"virtio-net-pci,netdev=lan,mac=52:54:00:11:22:{10 + i:02x}",
        "-virtfs",
        f"local,path={path},security_model=none,mount_tag=io",
    ]
    if role in SERVERS:
        cmd.extend(["-virtfs", f"local,path={work}/journal,security_model=none,mount_tag=journal"])
    with (work / f"{role}.log").open("wb") as out:
        proc = subprocess.Popen(
            cmd, stdin=subprocess.DEVNULL, stdout=out, stderr=out, pass_fds=(fd,)
        )
    peer.close()
    threading.Thread(target=net.forward, args=(i,), daemon=True).start()
    return proc


def wait_file(path, timeout=70):
    end = time.monotonic() + timeout
    while not path.exists():
        for marker in path.parent.parent.glob("*/failed"):
            kind, function, line = json.loads(marker.read_text())
            raise RuntimeError(
                f"{marker.parent.name} failed at {function} line {line} ({kind}) waiting for {path.name}"
            )
        if time.monotonic() > end:
            raise TimeoutError(path.name)
        time.sleep(0.1)
    return path


def receive(path, name):
    return json.loads(
        wait_file(
            path / name,
            640
            if name in {"loaded", "halfway", "reloaded", "resettled", "retry", "drained"}
            else 70,
        ).read_text()
    )


def send(path, name, data=True):
    tmp = path / (name + ".tmp")
    tmp.write_text(json.dumps(data))
    tmp.replace(path / name)


def soak_complete(minutes, elapsed):
    return minutes >= 4320 and elapsed >= 259200


def check_continuity(elapsed, boot_elapsed, vault_exit):
    if vault_exit is not None or abs(boot_elapsed - elapsed) > 1:
        raise RuntimeError("vault exited or host suspended during soak")


def soak(nodes, target, minutes, vault):
    receive(target, "soak_ready")
    participants = [target, *nodes]
    start = time.monotonic()
    boot = time.clock_gettime(time.CLOCK_BOOTTIME)
    for path in participants:
        send(path, "soak", minutes)
    for minute in range(minutes):
        reports = {}
        for path in participants:
            file = wait_file(path / f"minute-{minute}", 75)
            reports[path.name] = json.loads(file.read_text())
            file.unlink()
        for node in nodes:
            if reports[node.name]["sessions"] != (minute + 1) * 60:
                raise RuntimeError("session count")
            check_agent(node)
        check_continuity(
            time.monotonic() - start, time.clock_gettime(time.CLOCK_BOOTTIME) - boot, vault.poll()
        )
        print("SOAK", minute + 1, json.dumps(reports, sort_keys=True), flush=True)
    for node in nodes:
        if receive(node, "soak_done") != minutes:
            raise RuntimeError("incomplete edge")
        check_agent(node)
    balance = receive(target, "soak_done")
    elapsed = time.monotonic() - start
    check_continuity(elapsed, time.clock_gettime(time.CLOCK_BOOTTIME) - boot, vault.poll())
    if elapsed < minutes * 60 or elapsed > minutes * 60 + 30:
        raise RuntimeError("soak duration")
    print(
        "SOAK END",
        minutes,
        round(elapsed, 2),
        "72h",
        soak_complete(minutes, elapsed),
        balance,
        flush=True,
    )


def check_agent(node):
    log = (node / "didvan-agent.log").read_bytes()
    if any(
        error in log
        for error in (
            b"configuration sync failed",
            b"lease will expire",
            b"cannot read cumulative traffic",
            b"snapshot rejected",
            b"controller heartbeat failed",
            b"local core unavailable",
        )
    ):
        raise RuntimeError(f"{node.name} agent failed under soak")


def drill(work, procs, net, image):
    print("Limits in seconds: snapshot age", MAX_AGE, "recovery", MAX_RECOVERY, flush=True)
    for role in ROLES[:-1]:
        wait_file(work / role / "boot", 14)
    if len({(work / role / "boot").read_text() for role in ROLES[:-1]}) != 4:
        raise RuntimeError("not four kernels")
    print("PASS four separate kernels and empty ext4 volumes", flush=True)
    source, vault, *nodes, target = [work / role for role in ROLES]
    fixture = receive(source, "provisioned")
    for node in nodes:
        send(
            node,
            "access",
            dict(
                key=fixture["keys"][node.name], **{k: v["id"] for k, v in fixture["users"].items()}
            ),
        )
    ids = {node.name: receive(node, "metered") for node in nodes}
    print("PASS both agents received leases and each core echoed both test users", flush=True)
    send(source, "inventory", ids)
    print(
        "PASS didvan-backup ledger-serve mTLS roles, wrong ID and missing node denied, live capture",
        receive(source, "settled"),
        flush=True,
    )
    rounds = int((source / "rounds").read_text())
    if rounds:
        workers, size = (24, 32768) if (source / "heavy").exists() else (8, 8192)
        for node in nodes:
            send(node, "load")
        for node in nodes:
            receive(node, "loading")
        send(source, "loading")
        failures = receive(source, "rejected")
        print(
            "PASS concurrent inconsistent snapshots withheld and previous archive unchanged",
            failures,
            flush=True,
        )
        if (source / "heavy").exists():
            for node in nodes:
                if receive(node, "halfway") != workers * (rounds // 2):
                    raise RuntimeError("halfway session count")
            print("PASS both nodes reached half load, starting settlement retries", flush=True)
            send(source, "settle")
        for node in nodes:
            stats = receive(node, "loaded")
            if (
                stats["workers"] != workers
                or stats["sessions"] != workers * rounds
                or stats["bytes"] != workers * rounds * size * 2
            ):
                raise RuntimeError("load accounting")
            print("PASS", node.name, "workload", stats, flush=True)
        print(
            "PASS automatic settlement retries while agents remained live",
            receive(source, "retry"),
            flush=True,
        )
        print("PASS exact settlement after load", receive(source, "drained"), flush=True)
    freeze = time.monotonic()
    for node in nodes:
        send(node, "freeze")
    for node in nodes:
        receive(node, "frozen")
    send(source, "frozen", ids)
    local_id = receive(source, "ready")
    if len({*ids.values(), local_id}) != 3:
        raise RuntimeError("duplicate runtime IDs")
    print("PASS three distinct managed ledgers", flush=True)
    sent = receive(source, "sent")
    for method in ("PUT", "GET"):
        record = receive(vault, method)
        if record != {
            "sha256": sent["sha256"],
            "tls": "TLSv1.3",
            "bytes": sent["size"],
            "peer": "10.77.0.10",
        }:
            raise RuntimeError("TLS transfer mismatch")
    print(
        "PASS untrusted CA refused, authenticated TLSv1.3 PUT and GET verified",
        sent["size"],
        "bytes",
        flush=True,
    )
    print("Encrypted archive SHA-256", sent["sha256"], flush=True)
    send(nodes[1], "disconnect")
    receive(nodes[1], "offline")
    send(vault, "start_review", sent)
    previous = receive(vault, "planned")
    send(source, "planned")
    receive(source, "revoked")
    start = time.monotonic()
    procs["origin"].kill()
    procs["origin"].wait()
    (work / "origin.img").unlink()
    print("PASS original VM stopped and source volume removed after revocation", flush=True)
    age = start - freeze
    procs["recovery"] = launch(work, image, net, ROLES.index("recovery"))
    wait_file(target / "boot", 14)
    if len({(work / role / "boot").read_text() for role in ROLES}) != 5:
        raise RuntimeError("recovery kernel")
    send(
        target,
        "fenced",
        {
            "ledgers": dict(ids, local=local_id),
            "users": fixture["users"],
            "previous": previous,
            "sha256": sent["sha256"],
        },
    )
    cold = receive(vault, "cold")
    if cold != {
        "sha256": sent["sha256"],
        "tls": "TLSv1.3",
        "bytes": sent["size"],
        "peer": "10.77.0.14",
    }:
        raise RuntimeError("cold retrieval")
    print(
        "PASS fifth VM booted after fencing, blank ext4 and independent TLSv1.3 download",
        flush=True,
    )
    receive(target, "blocked")
    print("PASS unreachable second node prevented partial restore", flush=True)
    send(nodes[1], "reconnect")
    receive(nodes[1], "online")
    send(target, "busy")
    receive(target, "busy_blocked")
    send(nodes[1], "unlock")
    receive(nodes[1], "released")
    for node in nodes:
        send(node, "check_abort")
        receive(node, "unchanged")
    print(
        "PASS busy second ledger blocked activation, both originals intact, no pending receipt or published target",
        flush=True,
    )
    send(target, "retry")
    result = receive(target, "restored")
    print("PASS stale approval refused, confirmed restore on empty target", result, flush=True)
    receipts = receive(target, "receipts")
    for node in nodes:
        if receive(node, "rejoined") != ids[node.name]:
            raise RuntimeError("wrong ledger")
        receipt = receive(node, "download")
        if receipt != receipts[ids[node.name]]:
            raise RuntimeError("outbound ledger receipt")
    print(
        "PASS didvan-backup automatically activated both ledgers over TLSv1.3 mTLS, matched active hashes, attempt and rollback copies",
        flush=True,
    )
    print(
        "PASS both fresh agents rejoined, both cores passed traffic and denied revoked access",
        flush=True,
    )
    print(
        "PASS fresh heartbeats, subscriptions and settled usage",
        receive(target, "complete"),
        flush=True,
    )
    elapsed = time.monotonic() - start
    print("Seconds from freeze to fencing", round(age, 3), flush=True)
    print("Seconds from fencing to verified service", round(elapsed, 3), flush=True)
    print("Seconds including planned pause", round(age + elapsed, 3), flush=True)
    if age > MAX_AGE or elapsed > MAX_RECOVERY:
        raise RuntimeError("time budget exceeded")
    if (source / "heavy").exists():
        for node in nodes:
            send(node, "reload")
        for node in nodes:
            stats = receive(node, "reloaded")
            if (
                stats["sessions"] != 24 * 8
                or stats["bytes"] != 24 * 8 * 65536
                or stats["workers"] != 24
            ):
                raise RuntimeError("post-activation load accounting")
            print("PASS", node.name, "post-activation workload", stats, flush=True)
        print(
            "PASS post-activation traffic settled exactly", receive(target, "resettled"), flush=True
        )
    print("PASS M4 KVM cold recovery", flush=True)
    if (source / "soak_minutes").exists():
        soak(nodes, target, int((source / "soak_minutes").read_text()), procs["vault"])


def agent_diagnostics(work):
    for name in ("edge1", "edge2"):
        log = work / name / "didvan-agent.log"
        if log.exists():
            data = log.read_bytes()
            print(
                name,
                "agent sync failures",
                data.count(b"configuration sync failed"),
                "lease expiry warnings",
                data.count(b"lease will expire"),
                flush=True,
            )


def main(work, bins, core, rounds, heavy=False, lease_seconds=None, profile=False, soak_minutes=0):
    if lease_seconds is None:
        lease_seconds = 60 if heavy else 18
    print("Workload rounds", rounds, "heavy", heavy, "lease seconds", lease_seconds, flush=True)
    net = Network()
    procs = {}
    tools = [bins / name for name in ("didvan-server", "didvan-backup", "didvan-agent")] + [core]
    image = initramfs(work, tools)
    (work / "journal").mkdir()
    for index, role in enumerate(ROLES):
        path = work / role
        path.mkdir()
        (path / "role").write_text(role)
        (path / "rounds").write_text(str(rounds))
        (path / "lease").write_text(str(lease_seconds))
        if soak_minutes:
            (path / "soak_minutes").write_text(str(soak_minutes))
        if profile:
            (path / "profile").touch()
        if heavy:
            (path / "heavy").touch()
        (path / "address").write_text(f"10.77.0.{10 + index}")
        for tool in tools[:2] + [core] if role in SERVERS else tools[1:]:
            shutil.copyfile(tool, path / ("zurvan" if tool == core else tool.name))
    certificates(work, soak_minutes)
    for name in ("master", "recovery", "password", "receiver"):
        value = secrets.token_hex(32) + "Aa1!"
        for role in SERVERS:
            (work / role / name).write_text(value)
    try:
        for index, role in enumerate(ROLES[:-1]):
            procs[role] = launch(work, image, net, index)
        drill(work, procs, net, image)
    finally:
        for p in procs.values():
            if p.poll() is None:
                p.kill()
            p.wait()
        net.close()
        agent_diagnostics(work)
        if profile:
            for role in ("edge1", "edge2"):
                for phase in ("profile_before", "profile_after"):
                    path = work / role / phase
                    if path.exists():
                        print(role, phase, path.read_text(), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(
        description="Cold M4 recovery drill using five ephemeral Linux/KVM guests"
    )
    parser.add_argument(
        "bins", type=Path, help="directory with didvan-server, didvan-agent and didvan-backup"
    )
    parser.add_argument("core", type=Path, help="path to the zurvan executable")
    parser.add_argument(
        "--rounds",
        type=int,
        default=80,
        help="parallel bursts of eight sessions per node, zero for idle drill",
    )
    parser.add_argument(
        "--heavy", action="store_true", help="24 workers per node, 32 KiB each way per session"
    )
    parser.add_argument(
        "--lease-seconds",
        type=int,
        choices=(18, 60),
        help="controller and edge lease in seconds, default 60 for heavy and 18 otherwise",
    )
    parser.add_argument(
        "--meter-profile", action="store_true", help="measure Zurvan and guest disk activity"
    )
    parser.add_argument(
        "--soak-minutes",
        type=int,
        default=0,
        help="post-recovery mixed traffic, requires --rounds 0, 4320 for 72 h",
    )
    args = parser.parse_args()
    if args.soak_minutes and (args.rounds or not 1 <= args.soak_minutes <= 4320):
        parser.error("soak needs --rounds 0 and 1 to 4320 minutes")
    if args.heavy and not args.rounds:
        parser.error("--heavy requires nonzero rounds")
    if args.rounds != 0 and not 64 <= args.rounds <= 128:
        parser.error("use 0 or 64 to 128 rounds")
    if not os.access("/dev/kvm", os.R_OK | os.W_OK) or not KERNEL.is_file():
        parser.error(
            "requires /dev/kvm access and a readable matching kernel under /usr/lib/modules"
        )
    with tempfile.TemporaryDirectory(prefix="m4-kvm-") as directory:
        main(
            Path(directory),
            args.bins.resolve(),
            args.core.resolve(),
            args.rounds,
            args.heavy,
            args.lease_seconds,
            args.meter_profile,
            args.soak_minutes,
        )
