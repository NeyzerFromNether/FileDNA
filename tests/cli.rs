use std::{
    fs,
    path::PathBuf,
    process::Command,
    time::{SystemTime, UNIX_EPOCH},
};
static NEXT_FIXTURE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        let n = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "filedna-cli-{}-{n}-{}",
            std::process::id(),
            NEXT_FIXTURE.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("a.bin"), [0u8, 1, 2, 3]).unwrap();
        fs::write(dir.join("b.bin"), [0u8, 9, 2, 3, 7]).unwrap();
        Self(dir)
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        assert!(
            self.0
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("filedna-cli-")
        );
        let _ = fs::remove_dir_all(&self.0);
    }
}
#[test]
fn report_has_exact_counts_and_refuses_overwrite() {
    let f = Fixture::new();
    let out = f.0.join("report.html");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_filedna"))
            .arg(f.0.join("a.bin"))
            .arg(f.0.join("b.bin"))
            .arg("--output")
            .arg(&out)
            .arg("--no-open")
            .output()
            .unwrap()
    };
    let first = run();
    assert!(
        first.status.success(),
        "{}",
        String::from_utf8_lossy(&first.stderr)
    );
    let html = fs::read_to_string(&out).unwrap();
    assert!(html.contains("FileDNA"));
    assert!(html.contains("\"equal_bytes\":3"));
    assert!(html.contains("\"changed_bytes\":1"));
    assert!(html.contains("\"added_bytes\":1"));
    let second = run();
    assert!(!second.status.success());
    assert_eq!(fs::read_to_string(&out).unwrap(), html);
    assert_eq!(fs::read(f.0.join("a.bin")).unwrap(), [0, 1, 2, 3]);
    assert_eq!(fs::read(f.0.join("b.bin")).unwrap(), [0, 9, 2, 3, 7]);
}
#[test]
fn refuses_directory_input_and_existing_input_output() {
    let f = Fixture::new();
    let out = f.0.join("report.html");
    let r = Command::new(env!("CARGO_BIN_EXE_filedna"))
        .arg(&f.0)
        .arg(f.0.join("b.bin"))
        .arg("--output")
        .arg(&out)
        .arg("--no-open")
        .output()
        .unwrap();
    assert!(!r.status.success());
    assert!(!out.exists());
}

#[cfg(windows)]
#[test]
fn rejects_alternate_data_stream_paths_without_touching_input() {
    let f = Fixture::new();
    let a = f.0.join("a.bin");
    let b = f.0.join("b.bin");
    let ads = f.0.join("a.bin:report.html");
    let result = Command::new(env!("CARGO_BIN_EXE_filedna"))
        .arg(&a)
        .arg(&b)
        .arg("--output")
        .arg(&ads)
        .arg("--no-open")
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(!ads.exists());
    assert_eq!(fs::read(a).unwrap(), [0, 1, 2, 3]);
}

#[test]
fn redacted_json_preserves_counts_but_omits_names_and_samples() {
    let f = Fixture::new();
    let a = f.0.join("private-original.bin");
    let b = f.0.join("private-candidate.bin");
    fs::write(&a, b"secretA").unwrap();
    fs::write(&b, b"secretB!").unwrap();
    let out = f.0.join("report.json");
    let result = Command::new(env!("CARGO_BIN_EXE_filedna"))
        .args([&a, &b])
        .arg("--redact")
        .arg("--output")
        .arg(&out)
        .arg("--no-open")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let json = fs::read_to_string(&out).unwrap();
    assert!(json.starts_with('{') && json.ends_with('}'));
    assert!(json.contains(r#""redacted":true"#));
    assert!(json.contains(r#""equal_bytes":6"#));
    assert!(json.contains(r#""changed_bytes":1"#));
    assert!(json.contains(r#""added_bytes":1"#));
    assert!(!json.contains("private-"));
    assert!(!json.contains(r#""a_hex":"41""#));
    assert!(!json.contains(r#""b_hex":"42""#));
    assert!(json.contains(r#""a_hex":"""#));
    assert!(json.contains(r#""b_hex":"""#));
}
#[test]
fn json_report_retains_normal_samples_and_refuses_overwrite() {
    let f = Fixture::new();
    let out = f.0.join("report.json");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_filedna"))
            .arg(f.0.join("a.bin"))
            .arg(f.0.join("b.bin"))
            .arg("--output")
            .arg(&out)
            .arg("--no-open")
            .output()
            .unwrap()
    };
    assert!(run().status.success());
    let json = fs::read_to_string(&out).unwrap();
    assert!(json.contains(r#""redacted":false"#));
    assert!(json.contains(r#""a_name":"a.bin""#));
    assert!(json.contains(r#""a_hex":"01""#));
    assert!(json.contains(r#""b_hex":"09""#));
    assert!(!run().status.success());
    assert_eq!(json, fs::read_to_string(out).unwrap());
}

#[test]
fn redacted_html_contains_no_private_metadata_or_sample_values() {
    let f = Fixture::new();
    let a = f.0.join("private-material-A.bin");
    let b = f.0.join("private-material-B.bin");
    fs::write(&a, [0xAA, 0xBB, 0xCC]).unwrap();
    fs::write(&b, [0xDE, 0xAD, 0xBE]).unwrap();
    let out = f.0.join("report.html");
    let result = Command::new(env!("CARGO_BIN_EXE_filedna"))
        .args([&a, &b])
        .arg("--redact")
        .arg("--output")
        .arg(&out)
        .arg("--no-open")
        .output()
        .unwrap();
    assert!(result.status.success());
    let html = fs::read_to_string(out).unwrap();
    assert!(html.contains(r#""redacted":true"#));
    assert!(html.contains(r#""changed_bytes":3"#));
    assert!(!html.contains("private-material"));
    assert!(!html.contains("AA BB CC"));
    assert!(!html.contains("DE AD BE"));
}

#[test]
fn check_mode_reports_exit_status_without_creating_report() {
    let f = Fixture::new();
    let a = f.0.join("a.bin");
    let b = f.0.join("b.bin");
    let run = |right: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_filedna"))
            .arg("--check")
            .arg(&a)
            .arg(right)
            .env("TEMP", &f.0)
            .env("TMP", &f.0)
            .output()
            .unwrap()
    };
    let identical = run(&a);
    assert_eq!(identical.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&identical.stdout).contains("Identical"));
    let different = run(&b);
    assert_eq!(different.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&different.stdout).contains("Different"));
    assert_eq!(run(&f.0.join("missing.bin")).status.code(), Some(2));
    assert_eq!(fs::read_dir(&f.0).unwrap().count(), 2);
}
#[test]
fn check_rejects_output_and_missing_paths() {
    let f = Fixture::new();
    let out = f.0.join("must-not-exist.html");
    let r = Command::new(env!("CARGO_BIN_EXE_filedna"))
        .arg("--check")
        .arg(f.0.join("a.bin"))
        .arg(f.0.join("b.bin"))
        .arg("--output")
        .arg(&out)
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2));
    assert!(!out.exists());
    let r = Command::new(env!("CARGO_BIN_EXE_filedna"))
        .arg("--check")
        .stdin(std::process::Stdio::null())
        .output()
        .unwrap();
    assert_eq!(r.status.code(), Some(2));
}

fn run_with_input(args: &[&std::ffi::OsStr], input: &str) -> std::process::Output {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(env!("CARGO_BIN_EXE_filedna"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}
#[test]
fn one_filepath_prompts_for_candidate() {
    let f = Fixture::new();
    let a = f.0.join("a.bin");
    let b = f.0.join("b.bin");
    let out = f.0.join("drag-drop.json");
    let output = run_with_input(
        &[
            a.as_os_str(),
            "--output".as_ref(),
            out.as_os_str(),
            "--no-open".as_ref(),
        ],
        &format!("\"{}\"\n\n", b.display()),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        fs::read_to_string(out)
            .unwrap()
            .contains(r#""changed_bytes":1"#)
    );
}
#[test]
fn wizard_can_choose_redaction_without_cli_flags() {
    let f = Fixture::new();
    let a = f.0.join("a.bin");
    let b = f.0.join("b.bin");
    let out = f.0.join("wizard.json");
    let output = run_with_input(
        &[
            "--wizard".as_ref(),
            "--output".as_ref(),
            out.as_os_str(),
            "--no-open".as_ref(),
        ],
        &format!("\"{}\"\n\"{}\"\ny\n\n", a.display(), b.display()),
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let json = fs::read_to_string(out).unwrap();
    assert!(json.contains(r#""redacted":true"#));
    assert!(!json.contains("a.bin"));
    assert!(!json.contains(r#""b_hex":"09""#));
}

#[test]
fn cli_range_limit_keeps_aggregate_counts_and_rejects_unreasonable_limits() {
    let f = Fixture::new();
    let a = f.0.join("a.bin");
    let b = f.0.join("b.bin");
    let out = f.0.join("zero.json");
    let run = |cap: &str, out: &std::path::Path| {
        Command::new(env!("CARGO_BIN_EXE_filedna"))
            .args([&a, &b])
            .arg("--max-ranges")
            .arg(cap)
            .arg("--output")
            .arg(out)
            .arg("--no-open")
            .output()
            .unwrap()
    };
    assert!(run("0", &out).status.success());
    let json = fs::read_to_string(&out).unwrap();
    assert!(json.contains(r#""changed_bytes":1"#));
    assert!(json.contains(r#""ranges_total":2"#));
    assert!(json.contains(r#""ranges":[]"#));
    assert!(json.contains(r#""max_ranges":0"#));
    let out = f.0.join("bad.json");
    assert_eq!(run("4097", &out).status.code(), Some(2));
    assert!(!out.exists());
    assert_eq!(run("-1", &out).status.code(), Some(2));
    assert!(!out.exists());
}

#[test]
fn csv_is_metadata_only_and_explicitly_reports_truncated_preview() {
    let f = Fixture::new();
    let a = f.0.join("a.bin");
    let b = f.0.join("b.bin");
    let out = f.0.join("diff.csv");
    let run = || {
        Command::new(env!("CARGO_BIN_EXE_filedna"))
            .args([&a, &b])
            .arg("--max-ranges")
            .arg("1")
            .arg("--output")
            .arg(&out)
            .arg("--no-open")
            .output()
            .unwrap()
    };
    let result = run();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let csv = fs::read_to_string(&out).unwrap();
    assert_eq!(
        csv,
        "offset_decimal,offset_hex,length_bytes,kind\r\n1,0x1,1,changed\r\n"
    );
    assert!(String::from_utf8_lossy(&result.stdout).contains("1 of 2"));
    assert!(!run().status.success());
    assert_eq!(fs::read_to_string(out).unwrap(), csv);
}
