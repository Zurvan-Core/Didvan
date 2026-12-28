import argparse
import json
import re
import subprocess
import time


def get(path):
    return json.loads(subprocess.check_output(["pvesh", "get", path, "--output-format", "json"]))


def require(ok, reason):
    if not ok:
        raise RuntimeError(reason)


def inspect(vmid, expected, query=get):
    status = query("/cluster/status")
    require(any(m["type"] == "cluster" and m.get("quorate") == 1 for m in status), "no quorum")
    nodes = [m["name"] for m in status if m["type"] == "node"]
    require(len(nodes) >= 3 and all(m.get("online") == 1 for m in status if m["type"] == "node"),
            "need all cluster nodes online and at least three members")
    machines = [m for m in query("/cluster/resources") if m["id"] == f"qemu/{vmid}"]
    require(len(machines) == 1 and machines[0]["status"] == "running"
            and machines[0]["name"] == expected, "expected running control VM")
    cfg = query(f"/nodes/{machines[0]['node']}/qemu/{vmid}/config")
    require(not any(re.match(r"^(hostpci|usb|virtiofs|args|lock|hookscript|unused)", k)
                    for k in cfg), "unverified host dependency")
    disks = [v for k, v in cfg.items() if re.fullmatch(r"(virtio|ide|sata|scsi|efidisk|tpmstate)\d+", k)
             and not v.startswith("none,")]
    require(disks and all(":" in d and re.fullmatch(r"[a-zA-Z0-9._-]+", d.split(":")[0]) for d in disks), "unverified disk")
    for node in nodes:
        pools = {p["storage"] for p in query(f"/nodes/{node}/storage")
                 if p.get("active") == 1 and p.get("shared") == 1}
        require(all(d.split(":")[0] in pools for d in disks), "shared VM storage unavailable")
    return next((r for r in query("/cluster/ha/resources") if r["sid"] == f"vm:{vmid}"), None)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("vmid", type=int)
    parser.add_argument("expected_name")
    parser.add_argument("--apply-after-fencing-drill", action="store_true")
    args = parser.parse_args()
    resource = inspect(args.vmid, args.expected_name)
    sid = f"vm:{args.vmid}"
    if resource:
        require(resource.get("state", "started") == "started", "existing HA policy differs")
    elif not args.apply_after_fencing_drill:
        print("Preflight passed. No change made.")
        return
    else:
        subprocess.run(["ha-manager", "add", sid, "--state", "started"], check=True)
    for _ in range(60):
        if any(s.get("sid") == sid and s.get("state") == "started"
               for s in get("/cluster/ha/status/current")):
            print("HA service started", sid)
            return
        time.sleep(2)
    raise RuntimeError("HA manager did not report started, inspect cluster state")


if __name__ == "__main__":
    main()
