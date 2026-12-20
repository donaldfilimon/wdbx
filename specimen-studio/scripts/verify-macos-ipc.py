#!/usr/bin/env python3
"""Run the instrumented Studio IPC check in fresh hidden macOS processes."""

import argparse
import hashlib
import json
import mmap
import os
import re
import shutil
from pathlib import Path
import subprocess
import sys
from tempfile import TemporaryDirectory

ROOT = Path(__file__).resolve().parents[1]
IDENTIFIER = "com.donaldfilimon.wdbx-studio.offline-check"
MARKER = "wdbx-ipc-check:"


def require(condition, reason):
    if not condition:
        raise ValueError(reason)


def sha(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def check_result(stage, row):
    require(row.get("stage") == stage and row.get("ok") is True,
            f"Failed {stage} in the desktop client")
    if stage == "blank":
        require(row.get("empty") is True and row.get("revision") == 0,
                "Expected a separate empty store")
        return
    require(row.get("duplicate") is True and row.get("stale") is True and row.get("greeting") == 6,
            "Wrong greeting or stale revision result")
    require(row.get("revision") == (4 if stage == "text" else 6)
            and row.get("image") == (5 if stage == "text" else 6),
            "Unexpected image credit or number of commits")
    if stage == "text":
        require(row.get("progress", 0) > 0, "Expected native channel events")


def check_reopens(results):
    text, image, blank, cold = results
    require([r["stage"] for r in results] == ["text", "image", "blank", "cold"],
            "Unexpected process sequence")
    for row in (text, image, cold):
        for key in ("opened", "closed", "asset"):
            require(re.fullmatch(r"[0-9a-f]{64}", row.get(key, "")), "Missing content checksum")
    require(text["closed"] == image["opened"] and image["closed"] == cold["opened"] == cold["closed"],
            "Saved state changed across launches")
    require(text["opened"] != text["closed"] != image["closed"], "Expected two distinct changes")
    require(text["asset"] == image["asset"] == cold["asset"], "Image bytes changed on reopen")


def exercise(binary, container):
    # A normal binary ignores test arguments. Never use it as the test host.
    with binary.open("rb") as handle, mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as image:
        for literal in [IDENTIFIER, MARKER, "__wdbxOfflineStage", "explicit disposable profile required"]:
            require(image.find(literal.encode()) >= 0, "Missing test-only host marker")
    home, tmp = container / "home", container / "tmp"
    current, other = container / "current", container / "other"
    for directory in (home, tmp, current, other):
        directory.mkdir(mode=0o700)
    env = dict(HOME=str(home), CFFIXED_USER_HOME=str(home), TMPDIR=str(tmp) + "/",
               PATH="/usr/bin:/bin:/usr/sbin:/sbin", LANG="en_US.UTF-8")

    def invoke(store, stage):
        return subprocess.run(
            [binary, "--profile", store, "--stage", stage], cwd=container,
            env={**env, "WDBX_STUDIO_TEST_DATA": str(store)},
            stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, timeout=45, check=False,
        )

    marker = container / "offline-check"
    marker.write_text("wrong profile")
    denied = invoke(current, "text")
    require(denied.returncode == 2 and "explicit disposable profile required" in denied.stderr
            and not any(current.iterdir()), "Missing refusal before opening the store")
    marker.write_text(IDENTIFIER)
    results = []
    for stage in ("text", "image", "blank", "cold"):
        store = other if stage == "blank" else current
        run = invoke(store, stage)
        rows = [json.loads(line[len(MARKER):]) for line in run.stdout.splitlines()
                if line.startswith(MARKER)]
        require(len(rows) == 1, f"Expected one {stage} receipt. Process status {run.returncode}")
        row = rows[0]
        print(stage, row, flush=True)
        require(run.returncode == 0, f"Hidden host failed for {stage}")
        check_result(stage, row)
        results.append(row)
    check_reopens(results)
    return results


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--profile", type=Path, required=True,
                        help="New absolute directory for receipts and a temporary home")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("Requires macOS and the Studio desktop prerequisites")
    if not args.profile.is_absolute() or os.path.lexists(args.profile):
        parser.error("Use a new absolute --profile directory")
    for helper in ("llama-server", "sd-cli"):
        if not (ROOT / "src-tauri/binaries" / helper).is_file():
            parser.error(f"Prepare the pinned desktop helper {helper} first")
    args.profile.mkdir(mode=0o700)
    output = args.profile.resolve()
    normal = dict(os.environ, CARGO_NET_OFFLINE="true", RUSTUP_AUTO_INSTALL="0",
                  BUN_CONFIG_NO_INSTALL="1", CARGO_BUILD_JOBS="1")
    for key in ("TAURI_CONFIG", "VITE_NATIVE_E2E", "WDBX_OFFLINE_IPC", "WDBX_STUDIO_TEST_DATA"):
        normal.pop(key, None)
    target = Path(normal.get("CARGO_TARGET_DIR", ROOT / "target"))
    if not target.is_absolute():
        target = ROOT / target
    normal["CARGO_TARGET_DIR"] = str(target.resolve())
    binary = target / "debug/wdbx-studio-desktop"
    build = ["sh", "scripts/pinned-cargo.sh", "build", "--offline", "--locked",
             "--package", "wdbx-studio-desktop"]
    instrumented = dict(normal, VITE_NATIVE_E2E="1", WDBX_OFFLINE_IPC="1",
                        TAURI_CONFIG=json.dumps({"identifier": IDENTIFIER, "app": {"windows": []}}))
    try:
        subprocess.run([*build, "--features", "e2e"], cwd=ROOT, env=instrumented, check=True)
        with TemporaryDirectory(dir=output) as private:
            # Validate and launch only the private copy. A later build can
            # replace the Cargo output while these processes are running.
            host = Path(private) / "ipc-host"
            shutil.copyfile(binary, host)
            host.chmod(0o500)
            digest = sha(host)
            results = exercise(host, Path(private))
            require(sha(host) == digest, "Test host changed during the exercise")
    finally:
        # The build script populates desktop-dist in this checkout. Rebuild
        # immediately with the default features, also on a failed exercise.
        subprocess.run(build, cwd=ROOT, env=normal, check=True)
        subprocess.run([sys.executable, "-B", "scripts/check-production-bridge.py",
                        "--output", output / "production.json"], cwd=ROOT,
                       env=normal, stdout=subprocess.DEVNULL, check=True)
        with binary.open("rb") as handle, mmap.mmap(handle.fileno(), 0, access=mmap.ACCESS_READ) as image:
            for literal in (MARKER, "__wdbxOfflineStage", "explicit disposable profile required"):
                require(image.find(literal.encode()) < 0, "Unexpected test marker in normal host")
    evidence = {"schema": 1, "debugHost": digest, "ordinaryDebugHost": sha(binary),
                "mismatchedProfileRejected": True, "results": results}
    (output / "ipc.json").write_text(json.dumps(evidence, indent=2) + "\n")
    print("Private IPC stages and regular build exclusion passed.")


if __name__ == "__main__":
    main()
