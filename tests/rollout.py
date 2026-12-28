import os
import secrets
import sys
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "ops"))
import rollout as fleet

node = dict(host="lab", name="edgeA", controllers=["https://controller.test"], key_env="LAB_EDGE")


class Rollout(unittest.TestCase):
    def test_inventory(self):
        fleet.validate([node])
        for bad in ([node, node], [dict(node, host="-L")], [dict(node, controllers=["http://unsafe"])]):
            self.assertRaises(RuntimeError, fleet.validate, bad)

    def test_plan_and_identity(self):
        fleet.prepare(lambda path: None, node, False)
        self.assertRaises(RuntimeError, fleet.prepare, lambda path: {"project": {}}, node, True)

    @patch("time.sleep")
    def test_deploy(self, sleep):
        for state, rev, health, passes in [
            ("succeeded", "v1", "200", True), ("rolled_back", "v1", "200", False),
            ("succeeded", "v2", "200", False), ("succeeded", "v1", "skipped", False),
        ]:
            responses = iter([dict(ready_to_deploy=True), dict(deployment_id="1"),
                              dict(deployment=dict(state="cloning")),
                              dict(deployment=dict(state="activating")),
                              dict(deployment=dict(state=state, commit_sha=rev, health_result=health))])

            def api(*args):
                return next(responses)
            if passes:
                fleet.deploy(api, "v1")
            else:
                self.assertRaises(RuntimeError, fleet.deploy, api, "v1")

    @unittest.skipUnless(os.getenv("ISOLATED_RUSTOPS_SOCKET"), "requires disposable RustOps")
    def test_rustops(self):
        def api(path, body=None):
            return fleet.request(os.environ["ISOLATED_RUSTOPS_SOCKET"], path, body)
        self.assertIsNone(api(fleet.PATH))
        with patch.dict(os.environ, LAB_EDGE=secrets.token_hex(32)):
            fleet.prepare(api, node, True)
        before = api(fleet.PATH)["secrets"]
        self.assertEqual({s["key"] for s in before}, fleet.KEYS)
        fleet.prepare(api, node, True)
        self.assertEqual(api(fleet.PATH)["secrets"], before)
        self.assertTrue(api(fleet.PATH + "/deploy/dry-run", {})["ready_to_deploy"])


if __name__ == "__main__":
    unittest.main()
