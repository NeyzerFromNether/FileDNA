use filedna::{compare_with_limit, to_json};
use std::{
    env,
    fs::OpenOptions,
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

const TEMPLATE: &str = include_str!("report.html");
const MARKER: &str = "/*__FILEDNA_DATA__*/null";

fn help() {
    println!(
        "FileDNA {} | Local binary comparison\n\nUSAGE:\n    filedna [file-a file-b] [--output report.html|report.json|report.csv] [--redact] [--no-open] [--wizard] [--max-ranges N]\n    filedna --check file-a file-b\n\n--check compares without creating a report: exit 0 identical, 1 different, 2 error.\nWithout paths, FileDNA prompts for two files. With one path, it prompts for the candidate. --wizard prompts for privacy mode. No inputs are modified.\n--redact omits filenames and byte samples. JSON and CSV outputs are not opened automatically.\nThe report stays local but can include sensitive byte samples.\nComparison is offset-aligned, not semantic or edit-distance based.",
        env!("CARGO_PKG_VERSION")
    );
}
struct Options {
    a: PathBuf,
    b: PathBuf,
    output: Option<PathBuf>,
    open: bool,
    redact: bool,
    check: bool,
    max_ranges: usize,
    interactive: bool,
}

fn prompt(label: &str) -> Result<Option<PathBuf>, String> {
    print!("{label} > ");
    io::stdout().flush().map_err(|e| e.to_string())?;
    let mut line = String::new();
    io::stdin()
        .read_line(&mut line)
        .map_err(|e| e.to_string())?;
    let line = line.trim();
    if line.is_empty() {
        return Ok(None);
    }
    Ok(Some(PathBuf::from(
        line.strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(line),
    )))
}
fn parse() -> Result<Option<Options>, String> {
    let mut args = env::args_os().skip(1);
    let mut paths = Vec::new();
    let mut output = None;
    let mut open = true;
    let mut redact = false;
    let mut check = false;
    let mut wizard = false;
    let mut max_ranges = None;
    let mut literal = false;
    while let Some(arg) = args.next() {
        if !literal && arg == "--" {
            literal = true;
            continue;
        }
        if !literal && (arg == "--help" || arg == "-h") {
            help();
            return Ok(None);
        }
        if !literal && (arg == "--version" || arg == "-V") {
            println!("FileDNA {}", env!("CARGO_PKG_VERSION"));
            return Ok(None);
        }
        if !literal && (arg == "--output" || arg == "-o") {
            if output.is_some() {
                return Err("--output was supplied more than once".into());
            }
            output = Some(PathBuf::from(
                args.next().ok_or("--output requires a path")?,
            ));
            continue;
        }
        if !literal && arg == "--max-ranges" {
            if max_ranges.is_some() {
                return Err("--max-ranges supplied more than once".into());
            }
            let value = args.next().ok_or("--max-ranges requires 0..=4096")?;
            max_ranges = Some(
                value
                    .to_str()
                    .and_then(|v| v.parse::<usize>().ok())
                    .filter(|&v| v <= 4096)
                    .ok_or("--max-ranges requires 0..=4096")?,
            );
            continue;
        }
        if !literal && arg == "--wizard" {
            wizard = true;
            continue;
        }
        if !literal && arg == "--check" {
            check = true;
            continue;
        }
        if !literal && arg == "--redact" {
            redact = true;
            continue;
        }
        if !literal && arg == "--no-open" {
            open = false;
            continue;
        }
        if !literal && arg.to_string_lossy().starts_with('-') {
            return Err(format!("Unknown option: {}", arg.to_string_lossy()));
        }
        paths.push(PathBuf::from(arg));
        if paths.len() > 2 {
            return Err("Supply exactly two files".into());
        }
    }
    if check && (paths.len() != 2 || output.is_some() || redact || wizard) {
        return Err(
            "--check requires two paths and cannot be combined with --output, --redact, or --wizard".into(),
        );
    }
    let interactive = paths.len() < 2 || wizard;
    if interactive {
        println!(
            "FILEDNA / BINARY DIFFERENCE EXPLORER\n\nSelect two files by entering their paths. Press Enter to cancel.\nA is original; B is candidate. The report stays local."
        );
        if paths.is_empty() {
            let Some(a) = prompt("Original A")? else {
                return Ok(None);
            };
            paths.push(a);
        }
        if paths.len() == 1 {
            let Some(b) = prompt("Candidate B")? else {
                return Ok(None);
            };
            paths.push(b);
        }
        if !redact && (wizard || io::stdin().is_terminal()) {
            loop {
                print!("Hide file names and byte samples? [y/N] > ");
                io::stdout().flush().map_err(|e| e.to_string())?;
                let mut answer = String::new();
                io::stdin()
                    .read_line(&mut answer)
                    .map_err(|e| e.to_string())?;
                match answer.trim().to_ascii_lowercase().as_str() {
                    "y" | "yes" => {
                        redact = true;
                        break;
                    }
                    "" | "n" | "no" => break,
                    _ => println!("Enter y or n."),
                }
            }
        }
    }
    if paths.len() != 2 {
        return Err("Supply exactly two files (or none for interactive mode)".into());
    }
    let b = paths.pop().unwrap();
    let a = paths.pop().unwrap();
    Ok(Some(Options {
        a,
        b,
        output,
        open,
        redact,
        check,
        max_ranges: max_ranges.unwrap_or(256),
        interactive,
    }))
}
fn default_report() -> PathBuf {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    env::temp_dir().join(format!("FileDNA-{}-{now}.html", std::process::id()))
}
fn make_report(path: &Path, json: &str, html: bool) -> io::Result<()> {
    let content = if html {
        if TEMPLATE.matches(MARKER).count() != 1 {
            return Err(io::Error::other("Invalid report template"));
        }
        TEMPLATE.replacen(MARKER, json, 1)
    } else {
        json.to_owned()
    };
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    Ok(())
}
#[cfg(windows)]
fn open_report(path: &Path) -> bool {
    use std::{os::windows::ffi::OsStrExt, ptr};
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn ShellExecuteW(
            hwnd: *mut std::ffi::c_void,
            operation: *const u16,
            file: *const u16,
            parameters: *const u16,
            directory: *const u16,
            show: i32,
        ) -> isize;
    }
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let verb: Vec<u16> = std::ffi::OsString::from("open")
        .encode_wide()
        .chain(Some(0))
        .collect();
    unsafe {
        ShellExecuteW(
            ptr::null_mut(),
            verb.as_ptr(),
            wide.as_ptr(),
            ptr::null(),
            ptr::null(),
            1,
        ) > 32
    }
}
#[cfg(not(windows))]
fn open_report(path: &Path) -> bool {
    let app = if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    std::process::Command::new(app).arg(path).spawn().is_ok()
}
fn validate_path(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        for component in path.components() {
            match component {
                Component::Prefix(prefix) => match prefix.kind() {
                    Prefix::Disk(_)
                    | Prefix::VerbatimDisk(_)
                    | Prefix::UNC(_, _)
                    | Prefix::VerbatimUNC(_, _) => {}
                    _ => return Err("Device namespace paths are not supported.".into()),
                },
                Component::Normal(name) => {
                    let name = name.to_string_lossy();
                    if name.contains(':') {
                        return Err("NTFS alternate data stream paths are not supported.".into());
                    }
                    let stem = name
                        .trim_end_matches([' ', '.'])
                        .split('.')
                        .next()
                        .unwrap_or("")
                        .trim_end()
                        .to_ascii_uppercase();
                    let reserved = matches!(
                        stem.as_str(),
                        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
                    ) || ["COM", "LPT"].iter().any(|prefix| {
                        stem.strip_prefix(prefix).is_some_and(|suffix| {
                            matches!(
                                suffix,
                                "1" | "2"
                                    | "3"
                                    | "4"
                                    | "5"
                                    | "6"
                                    | "7"
                                    | "8"
                                    | "9"
                                    | "¹"
                                    | "²"
                                    | "³"
                            )
                        })
                    });
                    if reserved {
                        return Err("Reserved device names are not supported.".into());
                    }
                }
                _ => {}
            }
        }
    }
    #[cfg(not(windows))]
    let _ = path;
    Ok(())
}

fn run() -> Result<ExitCode, String> {
    let Some(o) = parse()? else {
        return Ok(ExitCode::SUCCESS);
    };
    validate_path(&o.a)?;
    validate_path(&o.b)?;
    if o.check {
        let c = compare_with_limit(&o.a, &o.b, 0).map_err(|e| format!("Comparison failed: {e}"))?;
        let same = c.changed_bytes == 0 && c.added_bytes == 0 && c.removed_bytes == 0;
        println!("{}", if same { "Identical" } else { "Different" });
        return Ok(if same {
            ExitCode::SUCCESS
        } else {
            ExitCode::from(1)
        });
    }
    let output = o.output.unwrap_or_else(default_report);
    validate_path(&output)?;
    if output.exists() {
        return Err(format!("Report already exists: {}", output.display()));
    }
    let extension = output.extension();
    let html = extension.is_some_and(|x| x.eq_ignore_ascii_case("html"));
    let csv = extension.is_some_and(|x| x.eq_ignore_ascii_case("csv"));
    if !html && !csv && !extension.is_some_and(|x| x.eq_ignore_ascii_case("json")) {
        return Err("Report must have an .html, .json or .csv extension".into());
    }
    println!("Comparing selected files, please wait...");
    let mut result = compare_with_limit(&o.a, &o.b, o.max_ranges)
        .map_err(|e| format!("Comparison failed: {e}"))?;
    if o.redact {
        result.redact();
    }
    let content = if csv {
        filedna::csv::to_csv(&result).map_err(|e| format!("CSV export failed: {e}"))?
    } else {
        to_json(&result)
    };
    make_report(&output, &content, html).map_err(|e| format!("Cannot create report: {e}"))?;
    if csv {
        println!(
            "CSV contains {} of {} difference ranges; omitted ranges are not exported.",
            result.ranges.len(),
            result.ranges_total
        );
    }
    let full = std::path::absolute(&output).unwrap_or(output);
    println!(
        "Equal: {} | changed: {} | added tail: {} | removed tail: {} bytes.\nComparison time: {} ms.\nReport: {}",
        result.equal_bytes,
        result.changed_bytes,
        result.added_bytes,
        result.removed_bytes,
        result.elapsed_ms,
        full.display()
    );
    if html && o.open && !open_report(&full) {
        eprintln!("Could not launch browser; open the report path manually.")
    }
    if o.interactive && (!o.open || !html) {
        println!("Press Enter to close.");
        let mut line = String::new();
        let _ = io::stdin().read_line(&mut line);
    }
    Ok(ExitCode::SUCCESS)
}
fn main() -> ExitCode {
    let interactive = env::args_os().len() == 1;
    match run() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("FileDNA: {e}");
            if interactive {
                eprintln!("Press Enter to close.");
                let mut line = String::new();
                let _ = io::stdin().read_line(&mut line);
            }
            ExitCode::from(2)
        }
    }
}
