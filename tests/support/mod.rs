//! Shared helpers for the tests: the oracle dump format, the C oracle runner,
//! the per-variant [`Config`] table, and the upstream test inputs.
#![allow(dead_code)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use inih_rs::c_compat::{self, Event};
use inih_rs::Config;

pub const MANIFEST_DIR: &str = env!("CARGO_MANIFEST_DIR");

/// Directory with the checked-in upstream test inputs and baselines.
pub fn upstream_tests_dir() -> PathBuf {
    PathBuf::from(MANIFEST_DIR).join("upstream/tests")
}

/// Path of a C oracle binary built by `build.rs` (feature `c-oracle`).
pub fn oracle_path(variant: &str) -> PathBuf {
    let dir = option_env!("INIH_ORACLE_DIR").unwrap_or_else(|| {
        panic!("no C oracle: run `cargo test --features c-oracle` with a C compiler")
    });
    PathBuf::from(dir).join(variant)
}

/// One entry of the dump format:
/// `E <hex(section)> <hex(name)> <hex(value)> <lineno>`.
fn push_hex(out: &mut String, field: Option<&[u8]>) {
    match field {
        None => out.push('-'),
        Some(bytes) => {
            out.push_str(&bytes.len().to_string());
            out.push(':');
            for byte in bytes {
                out.push_str(&format!("{byte:02x}"));
            }
        }
    }
}

fn push_event(out: &mut String, event: &Event<'_>) {
    out.push_str("E ");
    push_hex(out, Some(event.section));
    out.push(' ');
    push_hex(out, event.name);
    out.push(' ');
    push_hex(out, event.value);
    out.push_str(&format!(" {}\n", event.lineno));
}

/// Dump a parse done with the string reader (C: `ini_parse_string_length()`).
pub fn rust_dump(cfg: &Config, input: &[u8]) -> String {
    let mut out = String::new();
    let code = c_compat::parse_bytes(input, cfg, |event| {
        push_event(&mut out, &event);
        !(event.value == Some(b"REJECT"))
    });
    out.push_str(&format!("R {code}\n"));
    out
}

/// Dump a parse done with `fgets()`-style reads (C: `ini_parse_file()`).
pub fn rust_dump_reader(cfg: &Config, input: &[u8]) -> String {
    let mut out = String::new();
    let code = c_compat::parse_reader(std::io::Cursor::new(input.to_vec()), cfg, |event| {
        push_event(&mut out, &event);
        !(event.value == Some(b"REJECT"))
    });
    out.push_str(&format!("R {code}\n"));
    out
}

/// Run a C oracle binary. `args` selects the mode; `input` goes to stdin.
pub fn run_oracle(variant: &str, args: &[&str], input: &[u8]) -> Vec<u8> {
    let path = oracle_path(variant);
    let mut child = Command::new(&path)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .unwrap_or_else(|e| panic!("could not run C oracle {}: {e}", path.display()));
    let mut pipe = child.stdin.take().expect("stdin pipe");
    let data = input.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = pipe.write_all(&data);
    });
    let output = child.wait_with_output().expect("wait for C oracle");
    writer.join().expect("oracle stdin writer");
    assert!(
        output.status.success(),
        "C oracle {variant:?} exited with {:?}",
        output.status
    );
    output.stdout
}

/// Frame inputs for the oracle's `dumpmany` mode: `<len>\n<bytes>`.
pub fn frame_many(cases: &[Vec<u8>]) -> Vec<u8> {
    let mut framed = Vec::new();
    for case in cases {
        framed.extend_from_slice(format!("{}\n", case.len()).as_bytes());
        framed.extend_from_slice(case);
    }
    framed
}

/// The oracle names from `build.rs`, with the matching Rust [`Config`].
pub fn variant_configs() -> Vec<(&'static str, Config)> {
    let default = Config::default();
    vec![
        ("default", default.clone()),
        (
            "multiline0",
            Config {
                multiline: false,
                ..default.clone()
            },
        ),
        (
            "inline0",
            Config {
                inline_comments: false,
                ..default.clone()
            },
        ),
        (
            "inline_both",
            Config {
                inline_comment_prefixes: ";#".to_string(),
                ..default.clone()
            },
        ),
        (
            "stopfirst",
            Config {
                stop_on_first_error: true,
                ..default.clone()
            },
        ),
        (
            "novalue",
            Config {
                allow_no_value: true,
                ..default.clone()
            },
        ),
        (
            "newsection",
            Config {
                call_handler_on_new_section: true,
                ..default.clone()
            },
        ),
        (
            "maxline20",
            Config {
                max_line: 20,
                ..default.clone()
            },
        ),
        (
            "maxline2",
            Config {
                max_line: 2,
                ..default.clone()
            },
        ),
        (
            "trunc8",
            Config {
                max_section: 8,
                max_name: 8,
                ..default.clone()
            },
        ),
        (
            "bom0",
            Config {
                allow_bom: false,
                ..default
            },
        ),
    ]
}

/// Contents of every `*.ini` file in the upstream test directory, sorted.
pub fn upstream_ini_files() -> Vec<(String, Vec<u8>)> {
    let dir = upstream_tests_dir();
    let mut files: Vec<(String, Vec<u8>)> = std::fs::read_dir(&dir)
        .expect("read upstream/tests")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "ini" {
                return None;
            }
            let name = path.file_name()?.to_string_lossy().into_owned();
            Some((name, std::fs::read(&path).ok()?))
        })
        .collect();
    files.sort();
    files
}
