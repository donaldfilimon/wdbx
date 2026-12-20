"""Adversarial evidence controls on in-memory copies. No product state or live run logs."""
import copy
import importlib.util
import json
from pathlib import Path
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[2]
FOLDER = ROOT / "docs/completion/execution/evidence/2026-12-20-review"
SPEC = importlib.util.spec_from_file_location("local_review", FOLDER / "check.py")
review = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(review)


class LocalGapReview(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.original = review.packet((FOLDER / "packet.json").read_bytes())
        cls.register = json.loads((ROOT / review.REGISTER).read_text())

    def setUp(self):
        self.data = copy.deepcopy(self.original)

    def test_actual_register_and_named_declarations(self):
        paths = review.validate_mapping(self.data, self.register)
        self.assertIn(review.PROFILE, paths)
        for suite in self.data["suites"].values():
            review.declarations(suite, (ROOT / suite["path"]).read_text())

    def test_wrong_revision_or_prefix_refused_before_git(self):
        for value in [review.STUDIO, review.REVIEW[:7], "HEAD", "0" * 40]:
            with self.subTest(value=value), self.assertRaisesRegex(ValueError, "exact reviewed"):
                review.provenance(value)

    def test_current_implementation_bytes_must_match_both_commits(self):
        path = self.data["suites"]["cycle"]["path"]
        actual = (ROOT / path).read_bytes()
        for versions in [[b"different"], [actual, b"different"]]:
            with patch.object(review, "git", side_effect=versions):
                with self.assertRaisesRegex(ValueError, "Source differs"):
                    review.source(path)

    def test_wrong_source_file_and_parent_reference_refused(self):
        cycle = self.data["suites"]["cycle"]
        different = self.data["suites"]["growth"]["path"]
        with self.assertRaisesRegex(ValueError, "declaration"):
            review.declarations(cycle, (ROOT / different).read_text())
        for path in ["/outside", "tests/../source", "./source", "a\\b"]:
            with self.assertRaisesRegex(ValueError, "Invalid source"):
                review.source(path)

    def test_wrong_test_names_are_not_present(self):
        for key in ["cycle", "wasm", "scope"]:
            suite = self.data["suites"][key]
            alias = next(iter(suite["tests"]))
            suite["tests"][alias] += "_other"
            with self.subTest(suite=key), self.assertRaises(ValueError):
                review.declarations(suite, (ROOT / suite["path"]).read_text())

    def test_invented_or_missing_row_and_unknown_check_refused(self):
        for key in ["unknown", "missing", "invented"]:
            data = copy.deepcopy(self.data)
            if key == "unknown":
                data["gaps"]["S28"]["boundary"]["checks"].append("fabricated")
            elif key == "missing":
                del data["gaps"]["G05"]
            else:
                data["gaps"]["G06"] = data["gaps"]["G05"]
            with self.subTest(case=key), self.assertRaises(ValueError):
                review.validate_mapping(data, self.register)

    def test_even_real_test_substitution_invalidates_the_reviewed_packet(self):
        # Keep coverage and all names valid while attributing S16 to the S24 test.
        observation = self.data["gaps"]["S16"]["success"]
        observation["checks"] = ["atp"]
        review.validate_mapping(self.data, self.register)
        changed = json.dumps(self.data, ensure_ascii=False, indent=2) + "\n"
        with self.assertRaisesRegex(ValueError, "Packet bytes differ"):
            review.packet(changed.encode())

    def test_status_promotion_in_any_register_row_refused(self):
        register = copy.deepcopy(self.register)
        row = register["requirements"][-1]
        for key, value in [("status", "closed"), ("evidence_level", "C1"), ("test_result", "pass")]:
            with self.subTest(key=key), patch.dict(row, {key: value}):
                with self.assertRaisesRegex(ValueError, "Qualification drift"):
                    review.validate_mapping(self.data, register)

    def test_unjustified_positive_claim_or_missing_limit_refused(self):
        for update in [{"status": "verified"}, {"remaining": "  "}, {"qualification": "C1"}]:
            with self.subTest(change=update), patch.dict(self.data["gaps"]["CH04"], update):
                with self.assertRaisesRegex(ValueError, "unexpected claim"):
                    review.validate_mapping(self.data, self.register)

    def test_native_missing_ignored_duplicate_or_wrong_suite_refused(self):
        suite = self.data["suites"]["node"]
        name = suite["tests"]["node"]
        start = "     Running tests/node_boundary.rs (test)\n"
        line = f"test {name} ... ok\n"
        review.passed(suite, start + line)
        for text in [start, start + line.replace("ok", "ignored"), start + line * 2,
                     start + line.replace(name, name + "_other"), start + "Running tests/x.rs (x)\n" + line]:
            with self.assertRaises(ValueError):
                review.passed(suite, text)

    def test_browser_skip_and_wrong_suite_refused(self):
        suite = self.data["suites"]["resource"]
        line = "(pass) " + suite["tests"]["wasmTrace"] + " [3.29ms]\n"
        start = "bun test\ntests/resource-trace.test.js:\n"
        review.passed(suite, start + line)
        for text in [start + line.replace("pass", "skip"), start + line * 2,
                     start + "\ntests/other.test.js:\n" + line]:
            with self.assertRaises(ValueError):
                review.passed(suite, text)

    def test_missing_or_modified_receipts_are_not_successes(self):
        with patch.object(Path, "is_file", return_value=False):
            with self.assertRaisesRegex(ValueError, "Missing or linked"):
                review.receipts(self.data, FOLDER)
        with patch.object(Path, "is_file", return_value=True), patch.object(Path, "is_symlink", return_value=False):
            with patch.object(Path, "read_bytes", return_value=b"unverified"):
                with self.assertRaisesRegex(ValueError, "Receipt changed"):
                    review.receipts(self.data, FOLDER)


if __name__ == "__main__":
    unittest.main()
