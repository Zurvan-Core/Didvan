import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ops"))
from controller_ha import inspect


class Cluster(unittest.TestCase):
    def test_preflight(self):
        for fault in ("healthy", "quorum", "offline", "local", "disk", "host", "name"):
            data = {
                "/cluster/status": [dict(type="cluster", quorate=int(fault != "quorum"))]
                + [dict(type="node", name=n, online=int(n != "c" or fault != "offline")) for n in "abc"],
                "/cluster/resources": [dict(id="qemu/101", node="a", name="didvan", status="running")],
                "/nodes/a/qemu/101/config": dict(scsi0="rbd:vm-101-disk-0"),
                "/cluster/ha/resources": [],
            }
            for n in "abc":
                data[f"/nodes/{n}/storage"] = [dict(storage="rbd", active=1, shared=int(fault != "local"))]
            if fault == "disk":
                data["/nodes/a/qemu/101/config"]["efidisk0"] = "local:efi"
            if fault == "host":
                data["/nodes/a/qemu/101/config"]["hostpci0"] = "pci"
            if fault == "healthy":
                self.assertIsNone(inspect(101, "didvan", data.__getitem__))
            else:
                self.assertRaises(RuntimeError, inspect, 101, "other" if fault == "name" else "didvan",
                                  data.__getitem__)


if __name__ == "__main__":
    unittest.main()
