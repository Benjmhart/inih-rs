//! Shared helpers for the differential audit tests (`--features c-oracle`).
#![forbid(unsafe_code)]
#![allow(dead_code)]

use std::env;
use std::fmt::Write as _;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

use inih_rs::c_compat::{self, Event};
use inih_rs::native::{Document, Entry};
use inih_rs::Config;

pub const MANIFEST_DIR: &str = env!("CARGO_MANIFEST_DIR");

/// One compiled C oracle configuration paired with its matching Rust `Config`.
#[derive(Clone, Debug)]
pub struct Variant {
    pub name: &'static str,
    pub flags: &'static [&'static str],
    pub cfg: Config,
}

/// All 19 audited configurations: the 11 standard variants plus 8 additional
/// configurations covering `start_comment_prefixes`, empty inline prefixes,
/// minimum truncation sizes, small line buffers, and a combined configuration.
pub fn all_variants() -> Vec<Variant> {
    let default = Config::default();
    vec![
        Variant {
            name: "default",
            flags: &[],
            cfg: default.clone(),
        },
        Variant {
            name: "multiline0",
            flags: &["-DINI_ALLOW_MULTILINE=0"],
            cfg: Config {
                multiline: false,
                ..default.clone()
            },
        },
        Variant {
            name: "inline0",
            flags: &["-DINI_ALLOW_INLINE_COMMENTS=0"],
            cfg: Config {
                inline_comments: false,
                ..default.clone()
            },
        },
        Variant {
            name: "inline_both",
            flags: &["-DINI_INLINE_COMMENT_PREFIXES=\";#\""],
            cfg: Config {
                inline_comment_prefixes: ";#".to_string(),
                ..default.clone()
            },
        },
        Variant {
            name: "stopfirst",
            flags: &["-DINI_STOP_ON_FIRST_ERROR=1"],
            cfg: Config {
                stop_on_first_error: true,
                ..default.clone()
            },
        },
        Variant {
            name: "novalue",
            flags: &["-DINI_ALLOW_NO_VALUE=1"],
            cfg: Config {
                allow_no_value: true,
                ..default.clone()
            },
        },
        Variant {
            name: "newsection",
            flags: &["-DINI_CALL_HANDLER_ON_NEW_SECTION=1"],
            cfg: Config {
                call_handler_on_new_section: true,
                ..default.clone()
            },
        },
        Variant {
            name: "maxline20",
            flags: &["-DINI_MAX_LINE=20"],
            cfg: Config {
                max_line: 20,
                ..default.clone()
            },
        },
        Variant {
            name: "maxline2",
            flags: &["-DINI_MAX_LINE=2"],
            cfg: Config {
                max_line: 2,
                ..default.clone()
            },
        },
        Variant {
            name: "trunc8",
            flags: &["-DINI_MAX_SECTION=8", "-DINI_MAX_NAME=8"],
            cfg: Config {
                max_section: 8,
                max_name: 8,
                ..default.clone()
            },
        },
        Variant {
            name: "bom0",
            flags: &["-DINI_ALLOW_BOM=0"],
            cfg: Config {
                allow_bom: false,
                ..default.clone()
            },
        },
        Variant {
            name: "start_semi",
            flags: &["-DINI_START_COMMENT_PREFIXES=\";\""],
            cfg: Config {
                start_comment_prefixes: ";".to_string(),
                ..default.clone()
            },
        },
        Variant {
            name: "start_empty",
            flags: &["-DINI_START_COMMENT_PREFIXES=\"\""],
            cfg: Config {
                start_comment_prefixes: String::new(),
                ..default.clone()
            },
        },
        Variant {
            name: "start_custom",
            flags: &["-DINI_START_COMMENT_PREFIXES=\";#!\""],
            cfg: Config {
                start_comment_prefixes: ";#!".to_string(),
                ..default.clone()
            },
        },
        Variant {
            name: "inline_empty",
            flags: &["-DINI_INLINE_COMMENT_PREFIXES=\"\""],
            cfg: Config {
                inline_comment_prefixes: String::new(),
                ..default.clone()
            },
        },
        Variant {
            name: "maxsec1",
            flags: &["-DINI_MAX_SECTION=1", "-DINI_MAX_NAME=1"],
            cfg: Config {
                max_section: 1,
                max_name: 1,
                ..default.clone()
            },
        },
        Variant {
            name: "maxline3",
            flags: &["-DINI_MAX_LINE=3"],
            cfg: Config {
                max_line: 3,
                ..default.clone()
            },
        },
        Variant {
            name: "maxline4",
            flags: &["-DINI_MAX_LINE=4"],
            cfg: Config {
                max_line: 4,
                ..default.clone()
            },
        },
        Variant {
            name: "combo_all",
            flags: &[
                "-DINI_STOP_ON_FIRST_ERROR=1",
                "-DINI_ALLOW_NO_VALUE=1",
                "-DINI_CALL_HANDLER_ON_NEW_SECTION=1",
                "-DINI_INLINE_COMMENT_PREFIXES=\";#\"",
                "-DINI_MAX_LINE=24",
                "-DINI_MAX_SECTION=8",
                "-DINI_MAX_NAME=8",
            ],
            cfg: Config {
                stop_on_first_error: true,
                allow_no_value: true,
                call_handler_on_new_section: true,
                inline_comment_prefixes: ";#".to_string(),
                max_line: 24,
                max_section: 8,
                max_name: 8,
                ..default
            },
        },
    ]
}

/// Compile every oracle binary once per test process into a PID-scoped dir.
/// Panics loudly if the C compiler is unavailable or fails.
pub fn oracle_dir() -> &'static Path {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let manifest = Path::new(MANIFEST_DIR);
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("audit-oracle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create audit oracle directory");

        let cc = env::var("CC").unwrap_or_else(|_| "cc".to_string());
        let cflags: Vec<String> = env::var("CFLAGS")
            .unwrap_or_default()
            .split_whitespace()
            .map(str::to_owned)
            .collect();

        let ini_c = manifest.join("upstream/ini.c");
        let oracle_c = manifest.join("tests/support/audit_oracle.c");

        for variant in all_variants() {
            let exe = dir.join(variant.name);
            let mut cmd = Command::new(&cc);
            cmd.arg("-std=c99")
                .arg("-O2")
                .arg("-Wall")
                .arg("-Wextra")
                .arg("-DINI_HANDLER_LINENO=1")
                .args(&cflags);
            for flag in variant.flags {
                cmd.arg(flag);
            }
            let output = cmd
                .arg(&ini_c)
                .arg(&oracle_c)
                .arg("-o")
                .arg(&exe)
                .output()
                .unwrap_or_else(|e| panic!("failed to invoke C compiler {cc:?}: {e}"));
            assert!(
                output.status.success(),
                "audit C oracle {} failed to compile:\n{}",
                variant.name,
                String::from_utf8_lossy(&output.stderr)
            );
        }
        dir
    })
}

/// Run a compiled audit C oracle binary and return its stdout as UTF-8.
pub fn run_oracle(variant: &str, args: &[&str], input: &[u8]) -> String {
    let exe = oracle_dir().join(variant);
    let mut child = Command::new(&exe)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap_or_else(|e| panic!("failed to run audit C oracle {}: {e}", exe.display()));
    let mut stdin = child.stdin.take().expect("oracle stdin pipe");
    let data = input.to_vec();
    let writer = std::thread::spawn(move || {
        stdin.write_all(&data).expect("write to oracle stdin");
    });
    let output = child.wait_with_output().expect("wait for audit C oracle");
    writer.join().expect("oracle stdin writer thread panicked");
    assert!(
        output.status.success(),
        "audit C oracle {variant} ({args:?}) exited with {:?}\nstderr: {}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("oracle stdout must be valid UTF-8")
}

/// Frame cases for `dumpmany` / `dumpmanyfile` modes: `<len>\n<bytes>`.
pub fn frame_many(cases: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for case in cases {
        let _ = writeln!(out, "{}", case.len());
        out.extend_from_slice(case);
    }
    out
}

/// Lowercase hex encoding for diagnostics.
pub fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    s
}

fn push_hex(out: &mut String, field: Option<&[u8]>) {
    match field {
        None => out.push('-'),
        Some(bytes) => {
            let _ = write!(out, "{}:", bytes.len());
            for b in bytes {
                let _ = write!(out, "{b:02x}");
            }
        }
    }
}

fn should_accept(event: &Event<'_>, reject: bool) -> bool {
    if !reject {
        return true;
    }
    !(event.value == Some(b"REJECT")
        || event.name == Some(b"REJECT_NAME")
        || event.section == b"REJECT_SEC")
}

fn format_event(out: &mut String, event: &Event<'_>) {
    out.push_str("E ");
    push_hex(out, Some(event.section));
    out.push(' ');
    push_hex(out, event.name);
    out.push(' ');
    push_hex(out, event.value);
    let _ = writeln!(out, " {}", event.lineno);
}

pub fn rust_dump_bytes(cfg: &Config, input: &[u8], reject: bool) -> String {
    let mut out = String::new();
    let code = c_compat::parse_bytes(input, cfg, |event| {
        format_event(&mut out, &event);
        should_accept(&event, reject)
    });
    let _ = writeln!(out, "R {code}");
    out
}

pub fn rust_dump_str(cfg: &Config, input: &str, reject: bool) -> String {
    let mut out = String::new();
    let code = c_compat::parse_str(input, cfg, |event| {
        format_event(&mut out, &event);
        should_accept(&event, reject)
    });
    let _ = writeln!(out, "R {code}");
    out
}

pub fn rust_dump_reader(cfg: &Config, input: &[u8], reject: bool) -> String {
    let mut out = String::new();
    let code = c_compat::parse_reader(Cursor::new(input.to_vec()), cfg, |event| {
        format_event(&mut out, &event);
        should_accept(&event, reject)
    });
    let _ = writeln!(out, "R {code}");
    out
}

pub fn rust_dump_file(cfg: &Config, path: &Path, reject: bool) -> String {
    let mut out = String::new();
    let code = c_compat::parse_file(path, cfg, |event| {
        format_event(&mut out, &event);
        should_accept(&event, reject)
    });
    let _ = writeln!(out, "R {code}");
    out
}

fn decode_hex_field(field: &str) -> Option<Vec<u8>> {
    if field == "-" {
        return None;
    }
    let (len_str, hex) = field
        .split_once(':')
        .unwrap_or_else(|| panic!("invalid hex field: {field:?}"));
    let len: usize = len_str.parse().expect("field length");
    assert_eq!(hex.len(), len * 2, "hex length mismatch in {field:?}");
    let mut bytes = Vec::with_capacity(len);
    for i in 0..len {
        let b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).expect("valid hex byte");
        bytes.push(b);
    }
    Some(bytes)
}

/// Convert a single-case C oracle dump (from `*_ok` mode) into the expected
/// `native::Document` plus raw return code.
pub fn parse_c_dump_as_document(dump: &str) -> (Document, i32) {
    let mut entries = Vec::new();
    let mut code = None;
    for line in dump.lines() {
        if let Some(rest) = line.strip_prefix("E ") {
            let mut parts = rest.split(' ');
            let sec = decode_hex_field(parts.next().expect("section")).expect("non-null section");
            let name = decode_hex_field(parts.next().expect("name"));
            let value = decode_hex_field(parts.next().expect("value"));
            let lineno: u32 = parts.next().expect("lineno").parse().expect("u32 lineno");
            assert!(
                parts.next().is_none(),
                "extra tokens in event line: {line:?}"
            );
            if let Some(name_bytes) = name {
                entries.push(Entry {
                    section: String::from_utf8_lossy(&sec).into_owned(),
                    name: String::from_utf8_lossy(&name_bytes).into_owned(),
                    value: value.map(|v| String::from_utf8_lossy(&v).into_owned()),
                    lineno,
                });
            }
        } else if let Some(rest) = line.strip_prefix("R ") {
            assert!(code.is_none(), "duplicate R line in dump: {dump:?}");
            code = Some(rest.parse::<i32>().expect("i32 return code"));
        } else {
            panic!("unexpected oracle output line: {line:?}");
        }
    }
    let c_code = code.unwrap_or_else(|| panic!("missing R line in dump: {dump:?}"));
    let doc = Document {
        entries,
        first_error_line: if c_code > 0 {
            Some(c_code as u32)
        } else {
            None
        },
    };
    (doc, c_code)
}

/// Assert that a `native::Document` matches a single-case C `*_ok` dump on
/// every entry field, error line, `is_ok()`, `sections()`, and `get()`.
pub fn assert_native_matches_c(doc: &Document, c_dump: &str, context: &str) {
    let (expected, c_code) = parse_c_dump_as_document(c_dump);
    assert_eq!(
        doc, &expected,
        "{context}: document mismatch\nc_dump:\n{c_dump}"
    );
    assert_eq!(
        doc.is_ok(),
        c_code == 0,
        "{context}: is_ok mismatch (c_code={c_code})"
    );
    assert_eq!(
        doc.sections(),
        expected.sections(),
        "{context}: sections() mismatch"
    );
    for entry in &expected.entries {
        assert_eq!(
            doc.get(&entry.section, &entry.name),
            expected.get(&entry.section, &entry.name),
            "{context}: get({:?}, {:?}) mismatch",
            entry.section,
            entry.name
        );
    }
}

/// Split a `dumpmany*` C oracle dump into per-case dumps.
pub fn split_many_dumps(output: &str, expected_count: usize) -> Vec<&str> {
    let mut slices = Vec::with_capacity(expected_count);
    let mut offset = 0usize;
    let mut current_start: Option<usize> = None;

    for raw_line in output.split_inclusive('\n') {
        let line = raw_line.trim_end_matches('\n');
        if let Some(idx_str) = line.strip_prefix("C ") {
            let idx: usize = idx_str.parse().expect("case index");
            if let Some(start) = current_start {
                slices.push(&output[start..offset]);
            }
            assert_eq!(
                idx,
                slices.len(),
                "out-of-order case index in oracle output"
            );
            current_start = Some(offset + raw_line.len());
        }
        offset += raw_line.len();
    }
    if let Some(start) = current_start {
        slices.push(&output[start..offset]);
    }
    assert_eq!(
        slices.len(),
        expected_count,
        "oracle returned {} cases, expected {expected_count}",
        slices.len()
    );
    slices
}

/// All 14 upstream `.ini` files across `upstream/tests/`, `upstream/examples/`,
/// and `upstream/fuzzing/testcases/`.
pub fn all_upstream_ini_files() -> Vec<(String, Vec<u8>)> {
    let manifest = Path::new(MANIFEST_DIR);
    let mut files = Vec::new();
    let tests_dir = manifest.join("upstream/tests");
    let mut test_entries: Vec<PathBuf> = std::fs::read_dir(&tests_dir)
        .expect("read upstream/tests")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "ini"))
        .collect();
    test_entries.sort();
    for path in test_entries {
        let name = format!(
            "upstream/tests/{}",
            path.file_name().expect("file name").to_string_lossy()
        );
        let bytes = std::fs::read(&path).expect("read upstream test ini");
        files.push((name, bytes));
    }

    for rel in [
        "upstream/examples/test.ini",
        "upstream/fuzzing/testcases/case1.ini",
    ] {
        let path = manifest.join(rel);
        let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {rel}: {e}"));
        files.push((rel.to_string(), bytes));
    }
    files
}
