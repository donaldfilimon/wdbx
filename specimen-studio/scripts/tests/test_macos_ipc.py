"""Negative controls for the private macOS IPC check. No app launch."""
from pathlib import Path
import runpy
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPTS = Path(__file__).resolve().parents[1]
DRIVER = SCRIPTS / "verify-macos-ipc.py"
IPC = runpy.run_path(str(DRIVER))
BRIDGE = runpy.run_path(str(SCRIPTS / "check-production-bridge.py"))


class MacIpcTest(unittest.TestCase):
    def test_existing_profile_is_never_reused(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "kept").write_text("original")
            result = subprocess.run([sys.executable, "-B", DRIVER, "--profile", folder],
                                    capture_output=True, text=True, check=False)
            self.assertEqual(result.returncode, 2)
            self.assertEqual(list(folder.iterdir()), [folder / "kept"])
            self.assertEqual((folder / "kept").read_text(), "original")

    def test_ordinary_binary_cannot_start_with_test_arguments(self):
        with tempfile.TemporaryDirectory() as tmp, patch("subprocess.run") as invoke:
            folder = Path(tmp)
            binary = folder / "ordinary"
            binary.write_bytes(b"local executable without the private entry point")
            with self.assertRaisesRegex(ValueError, "test-only host marker"):
                IPC["exercise"](binary, folder)
            invoke.assert_not_called()
            self.assertEqual(list(folder.iterdir()), [binary])

    def test_no_ordinary_assets_with_check_markers(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            (folder / "index.html").write_text("<script src='bundle.js'></script>")
            script = folder / "bundle.js"
            script.write_text("void 0")
            self.assertEqual(len(BRIDGE["inspect_assets"](folder)), 2)
            for marker in BRIDGE["BRIDGE_MARKERS"]:
                script.write_bytes(b"/*" + marker + b"*/")
                with self.assertRaisesRegex(ValueError, "marker"):
                    BRIDGE["inspect_assets"](folder)

    def test_snapshot_and_pixel_bytes_survive_cold_reopen(self):
        rows = [
            dict(stage="text", opened="0"*64, closed="1"*64, asset="3"*64),
            dict(stage="image", opened="1"*64, closed="2"*64, asset="3"*64),
            dict(stage="blank"),
            dict(stage="cold", opened="2"*64, closed="2"*64, asset="3"*64),
        ]
        check = IPC["check_reopens"]
        check(rows)
        for index, field in [(0, "closed"), (1, "opened"), (1, "asset"), (3, "opened"), (3, "closed")]:
            changed = [row.copy() for row in rows]
            changed[index][field] = "e"*64
            with self.subTest(index=index, field=field), self.assertRaises(ValueError):
                check(changed)

    def test_all_observations_must_match_the_stage(self):
        check = IPC["check_result"]
        for stage in ("text", "image", "cold", "blank"):
            if stage == "blank":
                row = dict(stage=stage, ok=True, empty=True, revision=0)
            else:
                row = dict(stage=stage, ok=True, stale=True, duplicate=True, greeting=6,
                           image=5 if stage == "text" else 6, revision=4 if stage == "text" else 6)
                if stage == "text":
                    row["progress"] = 1
            check(stage, row)
            for field in row:
                without = row.copy()
                del without[field]
                with self.subTest(stage=stage, field=field), self.assertRaises(ValueError):
                    check(stage, without)


if __name__ == "__main__":
    unittest.main()
