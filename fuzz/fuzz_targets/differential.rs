//! Differential fuzz target: feed arbitrary bytes to both the safe Rust port
//! and the pinned C reference (the same length-framed subprocess oracles built
//! by `build.rs`) and assert that the event stream, line numbers, and error
//! code agree for every inih configuration.

#![no_main]

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::{Mutex, OnceLock};

use inih_rs::c_compat::{self, Event};
use inih_rs::Config;

fn variant_configs() -> Vec<(&'static str, Config)> {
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

struct Oracle {
    stdin: ChildStdin,
    stdout: BufReader<std::process::ChildStdout>,
    _child: Child,
}

impl Oracle {
    fn start(variant: &str, dir: &Path) -> Self {
        let binary = dir.join(variant);
        let mut child = Command::new(binary)
            .arg("interact")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("start C oracle");
        let stdin = child.stdin.take().expect("oracle stdin");
        let stdout = BufReader::new(child.stdout.take().expect("oracle stdout"));
        Oracle {
            stdin,
            stdout,
            _child: child,
        }
    }

    fn query(&mut self, input: &[u8]) -> String {
        writeln!(self.stdin, "{}", input.len()).expect("write length");
        self.stdin.write_all(input).expect("write input");
        self.stdin.flush().expect("flush C oracle");
        let mut output = String::new();
        loop {
            let mut line = String::new();
            let read = self.stdout.read_line(&mut line).expect("read C oracle");
            assert_ne!(read, 0, "C oracle exited unexpectedly");
            output.push_str(&line);
            if line.starts_with("R ") {
                return output;
            }
        }
    }
}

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

fn rust_dump(cfg: &Config, input: &[u8]) -> String {
    let mut out = String::new();
    let code = c_compat::parse_bytes(input, cfg, |event: Event<'_>| {
        out.push_str("E ");
        push_hex(&mut out, Some(event.section));
        out.push(' ');
        push_hex(&mut out, event.name);
        out.push(' ');
        push_hex(&mut out, event.value);
        out.push_str(&format!(" {}\n", event.lineno));
        !(event.value == Some(b"REJECT"))
    });
    out.push_str(&format!("R {code}\n"));
    out
}

struct Hub {
    jobs: Vec<(&'static str, Config, Oracle)>,
}

/// Directory holding the eleven `inih` oracle binaries.
///
/// `INIH_ORACLE_DIR` (honoured by `build.rs` too) is read first; otherwise the
/// oracles are built in-place with the crate's `c-oracle` feature and located
/// under the crate's `target/` directory (build.rs writes them to OUT_DIR there;
/// a set `CARGO_TARGET_DIR` moves them, so set `INIH_ORACLE_DIR` then).
fn oracle_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("INIH_ORACLE_DIR") {
        return PathBuf::from(dir);
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("fuzz crate has a parent");
    let status = Command::new("cargo")
        .args(["build", "--features", "c-oracle"])
        .current_dir(root)
        .status()
        .expect("run cargo build for the C oracles");
    assert!(status.success(), "failed to build the C oracles");
    find_dir(&root.join("target"), "inih-oracle").expect("inih-oracle under target/")
}

fn find_dir(root: &Path, name: &str) -> Option<PathBuf> {
    for entry in std::fs::read_dir(root).ok()? {
        let entry = entry.ok()?;
        let path = entry.path();
        if path.is_dir() {
            if path.file_name().is_some_and(|part| part == name) {
                return Some(path);
            }
            if let Some(found) = find_dir(&path, name) {
                return Some(found);
            }
        }
    }
    None
}

fn hub() -> &'static Mutex<Hub> {
    static HUB: OnceLock<Mutex<Hub>> = OnceLock::new();
    HUB.get_or_init(|| {
        let dir = oracle_dir();
        let jobs = variant_configs()
            .into_iter()
            .map(|(name, cfg)| {
                let oracle = Oracle::start(name, &dir);
                (name, cfg, oracle)
            })
            .collect();
        Mutex::new(Hub { jobs })
    })
}

libfuzzer_sys::fuzz_target!(|data: &[u8]| {
    let input = data;
    let mut hub = hub().lock().expect("oracle hub lock");
    for (variant, cfg, oracle) in hub.jobs.iter_mut() {
        let expected = oracle.query(input);
        let actual = rust_dump(cfg, input);
        assert_eq!(
            actual,
            expected,
            "variant={variant} input={}",
            String::from_utf8_lossy(input)
        );
    }
});
