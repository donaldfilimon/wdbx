//! Runs the README quickstart exactly as written, so the README cannot drift from the CLI.
#![cfg(unix)]

use std::path::Path;
use std::process::Command;

const BEGIN: &str = "<!-- quickstart:begin -->";
const END: &str = "<!-- quickstart:end -->";

/// The `sh` block between the quickstart markers in the repository README.
fn quickstart_script() -> String {
    let readme_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../README.md");
    let readme = std::fs::read_to_string(&readme_path).expect("read README.md");
    let section = readme
        .split_once(BEGIN)
        .and_then(|(_, rest)| rest.split_once(END))
        .map(|(section, _)| section)
        .expect(
            "README.md has a quickstart between the quickstart:begin and quickstart:end markers",
        );
    let (_, body) = section
        .split_once("```sh\n")
        .expect("the quickstart has a ```sh block");
    let (script, _) = body
        .split_once("\n```")
        .expect("the quickstart ```sh block is closed");
    script.to_owned()
}

#[test]
fn readme_quickstart_runs_as_written() {
    let script = quickstart_script();
    let dir = tempfile::tempdir().unwrap();
    let bin_dir = Path::new(env!("CARGO_BIN_EXE_wdbx")).parent().unwrap();
    let path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );

    let out = Command::new("sh")
        .args(["-eu", "-c", &script])
        .current_dir(dir.path())
        .env("PATH", path)
        .env_remove("WDBX_HOME")
        .output()
        .expect("run sh");

    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "quickstart failed\nstdout:\n{stdout}\nstderr:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let json_line = |prefix: &str| -> serde_json::Value {
        let line = stdout
            .lines()
            .find(|l| l.starts_with(prefix))
            .unwrap_or_else(|| panic!("no output line starting with {prefix} in:\n{stdout}"));
        serde_json::from_str(line).expect("JSON line")
    };
    assert_eq!(
        json_line(r#"{"blocks""#)["blocks"]
            .as_array()
            .unwrap()
            .len(),
        3
    );
    assert_eq!(
        json_line(r#"{"hits""#)["hits"][0]["text"],
        "the cat sat on the mat"
    );
    assert!(stdout.contains(r#""ok": true"#), "verify passed:\n{stdout}");
    assert!(
        stdout.contains(r#""total_blocks": 2"#),
        "the rewind left two notes:\n{stdout}"
    );
    assert!(
        stdout.contains("snapshot at seq=3 blocks=3"),
        "history before the rewind is still readable:\n{stdout}"
    );
    assert!(
        dir.path().join("store/wal").is_dir(),
        "store created in ./store"
    );
}
