"""Exercise the independent S27 reader against the earlier draw table and altered rows."""
import json
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest

STUDIO = Path(__file__).resolve().parents[2]
ORACLE = runpy.run_path(str(STUDIO / "scripts/verify-feedback-spans.py"))


def controls():
    """Make an independent positive control without calling the verifier's arithmetic."""
    draw = json.loads((STUDIO / "conformance/feedback-draw-v2.json").read_bytes())
    spans = json.loads((STUDIO / "conformance/feedback-spans-v1.json").read_bytes())
    cases = []
    for version in ("legacy", "current"):
        for layout in spans["layouts"]:
            order = "".join(sorted(set(layout), key=layout.index))
            for row in draw["cases"]:
                if row["seed"] not in spans["seeds"]:
                    continue
                updates = dict(zip(order, row[version]))
                hits, voters = sum(updates.values()), len(order)
                cases.append({
                    "version": version, "layout": layout, "seed": row["seed"],
                    "spans": len(spans["join"].join(layout).split(";")),
                    "green": layout, "order": order,
                    "from": [6, 5, 5], "to": [6 + updates["C"], 5 + updates.get("G", 0), 5],
                    "next": row["once" if voters == 1 else "twice"],
                    "message": f"{hits} of {voters} contributors changed strength after independent coin flips.",
                    "event": "feedback", "feedback": ["green"],
                    "retries": ["Invalid"] * len(spans["retries"]),
                })
    return cases


class FeedbackSpansTest(unittest.TestCase):
    def test_complete_table_in_any_order(self):
        rows = controls()
        self.assertEqual(len(rows), 80)
        self.assertEqual(ORACLE["verify"](rows), ORACLE["verify"](rows[::-1]))

    def test_missing_extra_and_duplicate_observations(self):
        rows = controls()
        for invalid in (rows[:-1], rows + rows[:1], rows[:-1] + rows[:1]):
            with self.assertRaises(ValueError):
                ORACLE["verify"](invalid)

    def test_each_record_rejects_wrong_counts_credit_and_retries(self):
        rows = controls()
        for index, row in enumerate(rows):
            changes = {
                "seed": True, "spans": row["spans"] + 1, "order": row["order"] + "C",
                "next": row["next"] + 1, "from": [6, 6, 5], "to": row["to"][:2] + [6],
                "event": "system", "message": "old result", "feedback": ["green", "green"],
                "retries": ["Invalid", "Invalid"],
            }
            for key, value in changes.items():
                with self.subTest(case=index, key=key), self.assertRaises(ValueError):
                    altered = rows.copy()
                    altered[index] = {**row, key: value}
                    ORACLE["verify"](altered)

    def test_log_label_duplicates_field_duplicates_and_truncation(self):
        rows = json.dumps(controls())
        name = "(pass) S27 green repetitions select each voter once\n"
        marker = "s27-host wasm\ns27-v1 "
        report = marker + rows + "\n" + name + " 0 fail\n"
        with tempfile.TemporaryDirectory() as session:
            path = Path(session) / "result"
            path.write_text(report)
            self.assertEqual(ORACLE["replay"](path, "wasm")["trials"], 80)
            for rejected in (
                report.replace("host wasm", "host native"), report + report,
                report.replace('{"version":', '{"version": "legacy", "version":', 1),
                marker + rows, report.replace(" 0 fail", " 1 fail"), report.replace(name, ""),
            ):
                path.write_text(rejected)
                with self.assertRaises(ValueError):
                    ORACLE["replay"](path, "wasm")

    def test_command_preserves_the_first_receipt_and_needs_both_hosts(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            rows = json.dumps(controls())
            native, wasm = root / "native", root / "wasm"
            native.write_text(
                "test green_repetition_uses_one_draw_per_distinct_voter_across_reopen ... \n"
                f"s27-host native\ns27-v1 {rows}\nok\n"
                "test result: ok. 1 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n"
            )
            wasm.write_text(f"s27-host wasm\ns27-v1 {rows}\n(pass) S27 green repetitions test\n 0 fail\n")

            def invoke(left, right, output):
                return subprocess.run([
                    sys.executable, "-B", ORACLE["__file__"], "--native", left,
                    "--wasm", right, "--profile", output,
                ], capture_output=True, timeout=10)

            first, fresh = root / "first", root / "fresh"
            result = invoke(native, wasm, first)
            self.assertEqual(result.returncode, 0, result.stderr)
            receipt = (first / "s27.json").read_bytes()
            self.assertEqual(json.loads(receipt)["wasm"]["trials"], 80)
            self.assertNotEqual(invoke(native, wasm, first).returncode, 0)
            self.assertNotEqual(invoke(native, native, fresh).returncode, 0)
            self.assertNotEqual(invoke(wasm, native, fresh).returncode, 0)
            self.assertFalse(fresh.exists())
            self.assertEqual((first / "s27.json").read_bytes(), receipt)


if __name__ == "__main__":
    unittest.main()
