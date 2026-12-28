import unittest

import m4_guest as guest
import test_m4_kvm as host


class Soak(unittest.TestCase):
    def test_exact_balance_per_window_and_heartbeat(self):
        guest.check_soak_balance(60, {"survivor": 2064384, "revoked": 32768}, 5)
        for active, revoked, age in [
            (2064385, 32768, 5),
            (2064384, 32767, 1),
            (2064384, 32768, 16),
            (2064384, 32768, -1),
        ]:
            with self.assertRaises(RuntimeError):
                guest.check_soak_balance(60, {"survivor": active, "revoked": revoked}, age)

    def test_rejects_growth_or_bad_tail(self):
        guest.check_soak_sample([10] * 60, 30000, 0, 100000000)
        for timings, rss, pending, free in [
            ([1] * 56 + [2100] * 4, 30000, 0, 100000000),
            ([5], 300000, 0, 100000000),
            ([5], 30000, 1, 100000000),
            ([5], 30000, 0, 1024),
        ]:
            with self.assertRaises(RuntimeError):
                guest.check_soak_sample(timings, rss, pending, free)

    def test_soak_rejects_lost_vault_or_suspend(self):
        host.check_continuity(901, 901.1, None)
        with self.assertRaises(RuntimeError):
            host.check_continuity(901, 901, 0)
        with self.assertRaises(RuntimeError):
            host.check_continuity(901, 912, None)

    def test_short_run_not_accepted_as_72_hours(self):
        self.assertFalse(host.soak_complete(1, 60))
        self.assertFalse(host.soak_complete(4320, 259199))
        self.assertTrue(host.soak_complete(4320, 259200))

    def test_heartbeat_age_requires_both_nodes(self):
        timestamps = {"edge1": "2026-12-28T00:00:00Z", "edge2": "2026-12-28T00:00:05+00:00"}
        self.assertEqual(guest.heartbeat_age(timestamps, 1798416010), 10)
        with self.assertRaises(RuntimeError):
            guest.heartbeat_age({"edge1": timestamps["edge1"]}, 1798416010)
