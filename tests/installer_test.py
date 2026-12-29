import io
import os
import sqlite3
import subprocess
import sys
import tarfile
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "packaging"))
import installer as inst
import pair


class Sandbox(inst.Stack):
    def __init__(self, root):
        super().__init__(root)
        self.running = False
        self.failure = None
        self.unit.parent.mkdir(parents=True)

    def owner(self, path):
        pass

    def ctl(self, command, *args):
        if command == "start":
            self.running = True
        if command in ("stop", "disable"):
            self.running = False

    def ready(self):
        if self.failure:
            func, self.failure = self.failure, None
            func()
            raise ValueError("Unhealthy")


class InstallTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.tmp = tempfile.TemporaryDirectory()
        cls.addClassCleanup(cls.tmp.cleanup)
        base = Path(cls.tmp.name)
        cls.private, cls.public = base / "key", base / "public"
        subprocess.run(["openssl", "genrsa", "-out", cls.private, "2048"], check=True)
        subprocess.run(
            ["openssl", "pkey", "-in", cls.private, "-pubout", "-out", cls.public], check=True
        )
        a = base / "source"
        a.mkdir()
        for name in (*inst.BINS, "REALITY-NOTICES"):
            (a / name).write_text(name)
        cls.source = a

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.stack = Sandbox(self.root)
        self.bundle = self.root / "offline"
        self.pair = {"platform": "linux-x86_64", "didvan": "1" * 40, "zurvan": "2" * 40}
        pair.build(self.source, self.bundle, self.pair)
        self.release("v1.0.0")

    def release(self, tag):
        pair.sign(self.bundle, self.pair, tag, self.private)

    def install(self, role="panel", **env):
        self.stack.install(role, "v1.0.0", self.bundle, self.public, env)

    def test_lifecycle(self):
        self.install()
        s = self.stack
        env = s.env.read_bytes()
        self.assertEqual(s.env.stat().st_mode & 0o777, 0o600)
        self.assertIn(b"DIDVAN_LISTEN=127.0.0.1:8443", env)
        self.assertTrue(os.access(s.cli, os.X_OK))
        self.release("v1.1.0")
        s.change("update", "v1.1.0", self.bundle)
        self.assertEqual(os.readlink(s.current), "v1.1.0")
        self.assertEqual(s.env.read_bytes(), env)
        s.change("rollback")
        self.assertEqual(os.readlink(s.current), "v1.0.0")
        s.uninstall()
        self.assertFalse(s.running)
        self.assertFalse(s.unit.exists())
        s.resume()
        self.assertTrue(s.running)
        self.assertEqual(s.env.read_bytes(), env)

    def test_no_data_overwrite(self):
        self.install("core")
        with self.assertRaises(ValueError):
            self.install()
        self.assertNotIn("DIDVAN_MASTER_KEY", self.stack.env.read_text())
        self.assertIn("127.0.0.1:9090", (self.stack.state / "data/zurvan.toml").read_text())

    def test_edge_credentials(self):
        for url in ("http://remote.test", "https://user@host", "https://host\nENV=bad"):
            with self.assertRaises(ValueError):
                self.install(
                    "edge", DIDVAN_CONTROLLER_URL=url, DIDVAN_API_KEY="key", DIDVAN_NODE_NAME="node"
                )
        self.install(
            "edge",
            DIDVAN_CONTROLLER_URL="https://lab.test",
            DIDVAN_NODE_NAME="node",
            DIDVAN_API_KEY="sample",
        )
        self.assertIn("DIDVAN_EDGE_LOCAL_ONLY=1", self.stack.env.read_text())
        self.assertNotIn("sample", self.stack.unit.read_text())

    def test_tampering(self):
        for name in (inst.ARCHIVE, inst.BOOT, inst.SIGNATURE, inst.MANIFEST):
            path = self.bundle / name
            original = path.read_bytes()
            path.write_bytes(b"X" + original[1:] if original[0] != 88 else b"Y" + original[1:])
            with self.subTest(name=name), self.assertRaises((ValueError, subprocess.CalledProcessError)):
                self.install()
            path.write_bytes(original)
            self.assertFalse(self.stack.state.exists())

    def test_invalid_archive(self):
        for name, kind in [
            ("../outside", tarfile.REGTYPE),
            ("zurvan", tarfile.SYMTYPE),
            ("zurvan", tarfile.LNKTYPE),
            ("zurvan", tarfile.REGTYPE),
        ]:
            with tarfile.open(self.bundle / inst.ARCHIVE, "w:gz") as archive:
                item = tarfile.TarInfo(name)
                item.type = kind
                item.size = 1
                archive.addfile(item, io.BytesIO(b"x"))
            with self.assertRaises(ValueError):
                self.release("v1.0.0")
        self.assertFalse((self.root / "outside").exists())

    def test_wrong_pair_and_replay(self):
        with self.assertRaises(ValueError):
            pair.sign(self.bundle, dict(self.pair, zurvan="3" * 40), "v1.0.1", self.private)
        self.install()
        for tag in ("v1.0.0", "v1.1.0", "v0.9.0", "../other", "v01.1.1"):
            with self.assertRaises(ValueError):
                self.stack.change("update", tag, self.bundle)
            self.assertTrue(self.stack.running)

    def test_auto_recovery(self):
        self.install()
        self.release("v1.2.3")
        self.stack.failure = lambda: None
        with self.assertRaisesRegex(ValueError, "Unhealthy"):
            self.stack.change("update", "v1.2.3", self.bundle)
        self.assertTrue(self.stack.running)
        self.assertEqual(os.readlink(self.stack.current), "v1.0.0")

    def test_schema_boundary(self):
        self.install()
        s = self.stack
        db = s.state / "data/didvan.db"

        def migrate():
            with sqlite3.connect(db) as conn:
                conn.execute("CREATE TABLE _sqlx_migrations (version, success, checksum)")
                conn.execute("INSERT INTO _sqlx_migrations VALUES (1,1,'migration')")

        self.release("v2.0.0")
        s.failure = migrate
        with self.assertRaisesRegex(ValueError, "Schema changed"):
            s.change("update", "v2.0.0", self.bundle)
        self.assertFalse(s.running)
        backup = next(s.backups.iterdir()).name
        self.assertTrue(db.exists())
        with self.assertRaisesRegex(ValueError, "Reconcile"):
            s.resume()
        s.change("restore", stamp=backup)
        self.assertFalse(db.exists())

    def test_restore_preserves_ledger(self):
        self.install()
        s = self.stack
        db, ledger = s.state / "data/example", s.state / "ledger/core.ledger"
        db.write_text("old")
        ledger.write_text("before")
        s.change("backup")
        backup = next(s.backups.iterdir())
        db.write_text("new")
        ledger.write_text("after")
        s.change("restore", stamp=backup.name)
        self.assertEqual(db.read_text(), "old")
        self.assertEqual(ledger.read_text(), "after")
        (backup / "config/service.env").write_text("modified")
        with self.assertRaisesRegex(ValueError, "Damaged backup"):
            s.change("restore", stamp=backup.name)
        self.assertTrue(s.running)

    def test_corrupt_database_rescue(self):
        self.install()
        s = self.stack
        s.change("backup")
        stamp = next(s.backups.iterdir()).name
        db = s.state / "data/didvan.db"
        db.write_bytes(b"corrupt")
        s.change("restore", stamp=stamp)
        self.assertFalse(db.exists())
        self.assertTrue(s.running)
        self.assertFalse((s.config / "previous").exists())

    def test_symlink_refused(self):
        self.install()
        (self.stack.state / "data/bad").symlink_to(self.private)
        with self.assertRaisesRegex(ValueError, "Unsafe state"):
            self.stack.change("backup")
        self.assertTrue(self.stack.running)

    def test_tunnel_no_execution_on_corruption(self):
        (self.bundle / inst.TUNNEL).write_bytes(b"bad")
        with patch("subprocess.run") as run, self.assertRaises(ValueError):
            inst.tunnel(self.bundle)
        run.assert_not_called()

    def test_online_download(self):
        def download(url, timeout):
            self.assertTrue(url.startswith(inst.BASE + "/Didvan/releases/download/v1.0.0/"))
            stream = io.BytesIO((self.bundle / url.split("/")[-1]).read_bytes())
            stream.geturl = lambda: url
            return stream

        with patch("urllib.request.urlopen", side_effect=download):
            self.stack.install("panel", "v1.0.0", None, self.public, {})
        self.assertTrue(self.stack.running)


if __name__ == "__main__":
    os.umask(0o077)
    unittest.main()
