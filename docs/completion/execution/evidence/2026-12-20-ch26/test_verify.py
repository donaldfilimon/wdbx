"""Negative controls on local copies in memory. Never rewrite a receipt."""
import unittest
from unittest.mock import patch

import verify


def suite(name, output):
    return (f"     Running tests/{name}.rs (target/debug/deps/{name}-abcdef01)\n"
            f"\nrunning 1 test\n{output}\n\n"
            "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured\n")


class CrossReferenceTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.rows = verify.verify_sources()
        cls.text = (verify.HERE / "README.md").read_text().split("\n## Reproduce\n")[0]
        cls.tests = verify.crosswalk(cls.text, cls.rows)

    def test_wrong_revision_refuses(self):
        # The immediately preceding revision lacks the history checks.
        with patch.object(verify, "REVISION", "c3268e4065003c17f0d858ce4c0b0f27bd3701c6"):
            with self.assertRaisesRegex(ValueError, "source differs"):
                verify.verify_sources()

    def test_missing_row_wrong_source_and_unsupported_claim_refuse(self):
        for old, new in [
            ("### 7. ", "#### 7. "),
            ("R12, §15 ·", "§16 ·"),
            ("- **Open**", "- **Qualified**"),
            ("remain\nopen at C0", "have\npassed at C1"),
            ("`node`, `state`", "`node`, `vision`"),
        ]:
            with self.subTest(old=old), self.assertRaises(ValueError):
                verify.crosswalk(self.text.replace(old, new, 1), self.rows)

    def test_wrong_file_name_and_line_refuse(self):
        for old, new in [
            ("tests/history_window.rs", "tests/conformance.rs"),
            (verify.CASE, "an_unrelated_test"),
            ("history_window.rs#L35", "history_window.rs#L36"),
        ]:
            with self.subTest(old=old), self.assertRaises(ValueError):
                verify.crosswalk(self.text.replace(old, new), self.rows)

    def test_pass_must_belong_to_correct_suite_once(self):
        checks = {"history": self.tests["history"]}
        passed = f"test {verify.CASE} ... ok"
        valid = suite("history_window", passed)
        verify.verify_native(checks, valid)
        wrong_suite = suite("history_window", "test unrelated ... ok") + suite("other", passed)
        for bad in [wrong_suite, valid + valid, valid.replace("... ok", "... ignored"),
                    valid.replace("0 failed", "1 failed"), valid.split("test result:")[0]]:
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                verify.verify_native(checks, bad)

    def test_history_sequence_and_all_reopens_are_required(self):
        marker = verify.MARKER + '["a","a*","a*b","a*bc","a*cd","a*cd","a*cd","a*de","de","d*e","d*ef","d*ef","d*fg"]'
        native = suite("history_window", f"test {verify.CASE} ... {marker}\nok")
        chrome = "".join(f"cold-studio-v1 window {i} 159.0.1\n" for i in range(3)) + marker
        verify.verify_history(native, chrome)
        for left, right in [
            (native.replace("a*cd", "acd"), chrome),
            (native, chrome.replace("d*fg", "afg")),
            (native, chrome.replace("window 1", "window 0")),
            (native.replace(verify.CASE, "wrong"), chrome),
            (native, native),
        ]:
            with self.subTest(left=left, right=right), self.assertRaises(ValueError):
                verify.verify_history(left, right)


if __name__ == "__main__":
    unittest.main()
