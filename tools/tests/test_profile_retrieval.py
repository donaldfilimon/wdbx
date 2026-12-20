"""Checks the local timing driver with synthetic data and no subprocesses."""
from copy import deepcopy
import unittest

from tools import profile_retrieval as profile


class ProfileTest(unittest.TestCase):
    def setUp(self):
        rows = [{
            "family_id": str(i),
            "candidates_before_filter": list(range(12)),
            "candidates": list(range(11)),
            "top1": i % 11,
            "disposition": "accepted",
        } for i in range(12)]
        self.reference = {
            "protocol_digest": "corpus",
            "state_hash_before": "ledger",
            "state_hash_after": "ledger",
            "measurement": {"a": 1},
            "outcome": "benefit",
            "baseline_output": rows,
            "candidate_output": deepcopy(rows),
        }
        self.expected = {"corpus_sha256": "corpus", "measurement": {"a": 1}, "outcome": "benefit"}
        self.trial = {
            "ledger": "ledger", "corpus": "corpus", "warmups": 2, "repetitions": 20,
            "answers": deepcopy(rows), "samples_ns": [[11] * 20 for _ in rows],
            "setup": {"load_ns": 3, "ledger_ns": 5, "projection_ns": 9, "index_ns": 4},
        }

    def test_exact_identity_and_result_parity(self):
        profile.check_reference(self.reference, self.expected)
        for mode in profile.ARMS:
            profile.check_trial(self.trial, mode, self.reference)
            for field in profile.FIELDS:
                with self.subTest(mode=mode, field=field):
                    altered = deepcopy(self.trial)
                    altered["answers"][1][field] = "changed"
                    with self.assertRaises(ValueError):
                        profile.check_trial(altered, mode, self.reference)

    def test_rejects_unmatched_filters_duplicate_families_and_pin_drift(self):
        for field in ("candidates_before_filter", "candidates"):
            altered = deepcopy(self.reference)
            altered["candidate_output"][0][field].reverse()
            with self.assertRaises(ValueError):
                profile.check_reference(altered, self.expected)
        for field in ("measurement", "outcome", "state_hash_after"):
            with self.assertRaises(ValueError):
                profile.check_reference({**self.reference, field: "different"}, self.expected)
        for arm in profile.ARMS.values():
            self.reference[arm][1] = self.reference[arm][0]
        with self.assertRaises(ValueError):
            profile.check_reference(self.reference, self.expected)

    def test_missing_or_nonpositive_samples_stop_the_comparison(self):
        for samples in ([], [3] * 19, [0] * 20, [False] * 20):
            self.trial["samples_ns"][4] = samples
            with self.assertRaises(ValueError):
                profile.check_trial(self.trial, "vector", self.reference)

    def test_rss_units_are_platform_specific_and_ranks_use_no_interpolation(self):
        self.assertEqual(profile.peak_bytes(9, "Darwin"), 9)
        self.assertEqual(profile.peak_bytes(9, "Linux"), 9216)
        with self.assertRaises(ValueError):
            profile.peak_bytes(9, "other")
        stats = profile.distribution(list(range(100, 0, -1)))
        self.assertEqual((stats["p50"], stats["p95"], stats["p99"]), (50, 95, 99))
