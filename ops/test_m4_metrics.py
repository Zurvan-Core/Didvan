import os
import sqlite3
import tempfile
import unittest
from pathlib import Path

import m4_guest as guest


class Measurements(unittest.TestCase):
    def test_wal_reuse_and_disk_counters(self):
        with tempfile.TemporaryDirectory() as work:
            disk = Path(work) / "stat"
            disk.write_text("1 0 2 3 4 0 6 7 0 0 0 0 0 0 0 15 16")
            path = Path(work) / "ledger"
            db = sqlite3.connect(path)
            try:
                db.execute("PRAGMA journal_mode=WAL")
                db.execute("CREATE TABLE sample(n)")
                before = guest.storage(os.getpid(), path, disk)
                db.execute("PRAGMA wal_checkpoint(RESTART)")
                db.execute("INSERT INTO sample VALUES (1)")
                db.commit()
                after = guest.storage(os.getpid(), path, disk)
                self.assertEqual(after["wal_cycle"], before["wal_cycle"] + 1)
                self.assertGreater(after["wal_bytes"], 32)
                self.assertGreater(after["wchar"], before["wchar"])
                self.assertEqual(after["vda_write_bytes"], 3072)
                self.assertEqual(after["vda_flushes"], 15)
            finally:
                db.close()
