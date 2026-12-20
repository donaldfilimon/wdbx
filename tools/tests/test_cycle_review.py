"""In-memory parser controls for the proposed S16/S28 review. No product pass claims."""
import copy
import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
DIRECTORY = ROOT / "docs/completion/execution/evidence/2026-12-20-cycle"
SPEC = importlib.util.spec_from_file_location("cycle_review", DIRECTORY / "verify.py")
review = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(review)


def parser_inputs(data):
    """Minimal synthetic output for parser tests only. Never used as run evidence."""
    native = "     Running tests/cycle_parity.rs (target/debug/deps/cycle_parity-abc)\n\nrunning 2 tests\n"
    wasm = "tests/cycle-parity.test.js:\n"
    for case, item in data["cases"].items():
        line = f"cycle-parity-v1 {case} {review.compact(item['observed_rows'])}\n"
        native += f"test {item['native']} ... " + line + "ok\n"
        wasm += line + f"(pass) {item['wasm']} [1ms]\n"
    return {
        "native": native + "\ntest result: ok. 2 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out;",
        "wasm": wasm + "\n 2 pass\n 0 fail\n",
        "build": "$ sh scripts/build-wasm.sh\nFinished `release` profile",
    }


class ReviewControls(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.raw = (DIRECTORY / "proposal-v1.json").read_bytes()
        cls.record = review.load(cls.raw)
        cls.fixture = json.loads((ROOT / "specimen-studio/conformance/cycle-parity-v1.json").read_text())

    def test_current_fixture_and_names_match_the_scoped_record(self):
        review.compare_cases(self.record, self.fixture)
        self.assertEqual(review.observed(self.record, parser_inputs(self.record)), "cycle_parity-abc")

    def test_wrong_source_and_transitive_input_rejected(self):
        with self.assertRaisesRegex(ValueError, "source revision"):
            review.sources(self.record, "HEAD")
        # Hold the historical checkout fixed for this isolated mutation.
        path = "specimen-studio/native/specimen-kernel/src/engine/resources.rs"
        inventory = self.record["input_roots"]
        self.assertIn("specimen-studio/native/specimen-kernel", inventory)
        data = {**self.record, "input_count": 1,
                "input_sha256": review.digest(f"{review.digest(b'original')}  {path}\n".encode())}
        git = [self.record["tree"], review.SOURCE, review.SOURCE, "", "", "", path]
        with patch.object(review, "git", side_effect=git), patch.object(review, "read", return_value=b"changed"):
            with self.assertRaisesRegex(ValueError, "inputs differ"):
                review.sources(data, review.SOURCE)

    def test_changed_status_approval_and_qualification_are_not_supported(self):
        for field, value in [("independent_review", "accepted"), ("qualification", "C1"),
                             ("status", "passed"), ("format", "other")]:
            raw = (json.dumps({**self.record, field: value}, indent=2) + "\n").encode()
            with self.assertRaisesRegex(ValueError, "Proposal bytes"):
                review.load(raw)
            # Even if a digest were updated, this format cannot convey approval.
            with patch.object(review, "PIN", review.digest(raw)), self.assertRaisesRegex(ValueError, "qualification"):
                review.load(raw)

    def test_case_coverage_and_unsupported_fixture_version(self):
        for case in review.CASES:
            data = copy.deepcopy(self.record)
            del data["cases"][case]
            with self.assertRaisesRegex(ValueError, "coverage"):
                review.compare_cases(data, self.fixture)
        with self.assertRaisesRegex(ValueError, "coverage"):
            review.compare_cases(self.record, {**self.fixture, "version": 2})

    def test_same_wrong_answer_on_both_hosts_is_refused(self):
        for old, new in [("lamp lit", "unrelated"), ("[true,1,9,true", "[true,1,10,false")]:
            logs = {k: v.replace(old, new) for k, v in parser_inputs(self.record).items()}
            with self.assertRaisesRegex(ValueError, "divergent"):
                review.observed(self.record, logs)

    def test_missing_duplicate_or_changed_projection_fails(self):
        for host in ["wasm", "native"]:
            for old, new in [("cycle-parity-v1 S16 ", ""), ("cycle-parity-v1 S16 ", "cycle-parity-v1 S16 " * 2),
                             ("Invalid", "Wrong"), ("false,42,10", "false,42,9")]:
                logs = parser_inputs(self.record)
                logs[host] = logs[host].replace(old, new)
                with self.assertRaises(ValueError):
                    review.observed(self.record, logs)

    def test_skips_renames_or_misattributed_suite_fail(self):
        for host, token, replacement in [
            ("wasm", "(pass)", "(skip)"), ("native", "0 ignored", "1 ignored"),
            ("native", "s16_cycle_parity", "unrelated"), ("wasm", "S28 cycle", "S24 cycle"),
            ("native", "tests/cycle_parity.rs", "tests/other.rs"),
            ("wasm", "tests/cycle-parity.test.js:", "tests/other.test.js:"),
            ("wasm", "cycle-parity-v1 S16", "tests/other.test.js:\ncycle-parity-v1 S16"),
            ("build", "Finished", "Failed"),
        ]:
            logs = parser_inputs(self.record)
            logs[host] = logs[host].replace(token, replacement)
            with self.subTest(host=host, token=token), self.assertRaises(ValueError):
                review.observed(self.record, logs)

    def test_missing_or_changed_receipt_refused(self):
        with patch.object(review, "read", return_value=b"unrelated"), self.assertRaisesRegex(ValueError, "receipt"):
            review.historical(self.record, DIRECTORY)
        with self.assertRaisesRegex(ValueError, "Missing"):
            review.historical(self.record, DIRECTORY)

    def test_wrong_host_versions_and_changed_artifacts_are_explicit_differences(self):
        for group in ["environment", "artifacts"]:
            values = self.record[group]
            for key in values:
                with self.subTest(group=group, key=key), self.assertRaisesRegex(ValueError, key):
                    review.match_fields(values, {**values, key: "different"}, group)

    def test_source_only_mode_cannot_attest_a_run(self):
        with patch.object(review, "sources", return_value=review.SOURCE), patch.object(review, "replay") as launch:
            result = review.verify(review.SOURCE)
        launch.assert_not_called()
        self.assertEqual(result["mode"], "source only")
        self.assertEqual(result["environment"], "not checked")
        self.assertEqual(result["artifacts"], "not checked")
        self.assertNotIn("matched_rows", result)


if __name__ == "__main__":
    unittest.main()
