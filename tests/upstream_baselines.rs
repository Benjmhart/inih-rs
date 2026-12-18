//! Port of upstream's test suite.
//!
//! Upstream runs `tests/unittest.sh`: it compiles `tests/unittest.c` (or
//! `unittest_string.c`, `unittest_alloc.c`) once per inih configuration and
//! compares stdout with the checked-in `tests/baseline_*.txt` files. The same
//! dumper and the same printf formats are reproduced here, so the Rust port is
//! compared with the very baselines upstream ships.
#![forbid(unsafe_code)]

mod support;

use std::path::PathBuf;

use support::upstream_tests_dir;

use inih_rs::c_compat::{self, Event};
use inih_rs::Config;

/// State of upstream's `dumper()`: the `User` global and `Prev_section`.
#[derive(Debug, Default)]
struct Dumper {
    /// Value of the `user` pointer as seen by the last handler call.
    user: i32,
    /// Value the next handler call will see (upstream's `u`, starts at 100).
    user_in: i32,
    prev_section: Vec<u8>,
    /// Print `;  line N` like `-DINI_HANDLER_LINENO=1`.
    print_lineno: bool,
    /// Only upstream's `unittest_alloc.c` dumper skips the NULL checks.
    null_checks: bool,
    /// Captured stdout of the C test program.
    out: String,
}

impl Dumper {
    fn new(user_in: i32) -> Self {
        Self {
            user_in,
            null_checks: true,
            ..Self::default()
        }
    }

    fn event(&mut self, event: &Event<'_>) -> bool {
        self.user = self.user_in;
        let section_changed = event.section != self.prev_section.as_slice();
        if (self.null_checks && event.name.is_none()) || section_changed {
            self.out.push_str("... [");
            self.out.push_str(&String::from_utf8_lossy(event.section));
            self.out.push_str("]\n");
            self.prev_section = event.section.to_vec();
        }
        let name = match event.name {
            None => return true,
            Some(name) => name,
        };
        let value = event.value;
        self.out.push_str("... ");
        self.out.push_str(&String::from_utf8_lossy(name));
        if let Some(value) = value {
            self.out.push('=');
            self.out.push_str(&String::from_utf8_lossy(value));
        }
        self.out.push(';');
        if self.print_lineno {
            self.out.push_str(&format!("  line {}", event.lineno));
        }
        self.out.push('\n');
        match value {
            None => true,
            Some(value) => !(name == b"user" && value == b"parse_error"),
        }
    }
}

/// Run one case of upstream's `unittest.c` and return its whole stdout.
fn run_unittest(cfg: &Config, print_lineno: bool, files: &[&str]) -> String {
    let dir = upstream_tests_dir();
    let mut dumper = Dumper::new(100);
    dumper.print_lineno = print_lineno;
    let mut user = 100;
    for file in files {
        dumper.prev_section.clear();
        let path: PathBuf = dir.join(file);
        let code = c_compat::parse_file(&path, cfg, |event| dumper.event(&event));
        let summary = format!("{file}: e={code} user={}\n", dumper.user);
        dumper.out.push_str(&summary);
        user += 1;
        dumper.user_in = user;
    }
    dumper.out
}

const UNITTEST_FILES: &[&str] = &[
    "no_file.ini",
    "normal.ini",
    "bad_section.ini",
    "bad_comment.ini",
    "user_error.ini",
    "multi_line.ini",
    "bad_multi.ini",
    "bom.ini",
    "duplicate_sections.ini",
    "no_value.ini",
    "long_section.ini",
    "long_line.ini",
    "name_only_after_error.ini",
];

fn baseline(name: &str) -> Vec<u8> {
    let path = upstream_tests_dir().join(format!("baseline_{name}.txt"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

fn compare(name: &str, actual: &str) {
    let expected = String::from_utf8_lossy(&baseline(name)).into_owned();
    if expected != actual {
        let diff: Vec<String> = expected
            .lines()
            .zip(actual.lines())
            .enumerate()
            .filter(|(_, (want, got))| want != got)
            .map(|(i, (want, got))| {
                format!("  line {}: want {want:?}\n            got  {got:?}", i + 1)
            })
            .take(5)
            .collect();
        panic!(
            "baseline_{name}.txt differs ({} lines expected, {} got)\n{}",
            expected.lines().count(),
            actual.lines().count(),
            diff.join("\n")
        );
    }
}

#[test]
fn baseline_multi() {
    let actual = run_unittest(&Config::default(), false, UNITTEST_FILES);
    compare("multi", &actual);
}

#[test]
fn baseline_multi_max_line() {
    let cfg = Config {
        max_line: 20,
        ..Config::default()
    };
    compare("multi_max_line", &run_unittest(&cfg, false, UNITTEST_FILES));
}

#[test]
fn baseline_single() {
    let cfg = Config {
        multiline: false,
        ..Config::default()
    };
    compare("single", &run_unittest(&cfg, false, UNITTEST_FILES));
}

#[test]
fn baseline_disallow_inline_comments() {
    let cfg = Config {
        inline_comments: false,
        ..Config::default()
    };
    compare(
        "disallow_inline_comments",
        &run_unittest(&cfg, false, UNITTEST_FILES),
    );
}

#[test]
fn baseline_stop_on_first_error() {
    let cfg = Config {
        stop_on_first_error: true,
        ..Config::default()
    };
    compare(
        "stop_on_first_error",
        &run_unittest(&cfg, false, UNITTEST_FILES),
    );
}

#[test]
fn baseline_handler_lineno() {
    compare(
        "handler_lineno",
        &run_unittest(&Config::default(), true, UNITTEST_FILES),
    );
}

#[test]
fn baseline_call_handler_on_new_section() {
    let cfg = Config {
        call_handler_on_new_section: true,
        ..Config::default()
    };
    compare(
        "call_handler_on_new_section",
        &run_unittest(&cfg, false, UNITTEST_FILES),
    );
}

#[test]
fn baseline_allow_no_value() {
    let cfg = Config {
        allow_no_value: true,
        ..Config::default()
    };
    compare("allow_no_value", &run_unittest(&cfg, false, UNITTEST_FILES));
}

// The heap variants only change where the line buffer lives. `unittest.sh`
// builds them with INI_USE_STACK=0; without realloc the buffer size is
// INI_INITIAL_ALLOC, with realloc it grows up to INI_MAX_LINE. Both give the
// same parse result as the stack variant with an equivalent `max_line`, which
// this port models with `Config::max_line` (the Rust port has no allocator
// strategy - see PORTING.md).

#[test]
fn baseline_heap() {
    // -DINI_USE_STACK=0, INI_INITIAL_ALLOC=INI_MAX_LINE=200
    compare(
        "heap",
        &run_unittest(&Config::default(), false, UNITTEST_FILES),
    );
}

#[test]
fn baseline_heap_max_line() {
    // -DINI_USE_STACK=0 -DINI_MAX_LINE=20 -DINI_INITIAL_ALLOC=20
    let cfg = Config {
        max_line: 20,
        ..Config::default()
    };
    compare("heap_max_line", &run_unittest(&cfg, false, UNITTEST_FILES));
}

#[test]
fn baseline_heap_realloc() {
    // -DINI_USE_STACK=0 -DINI_ALLOW_REALLOC=1 -DINI_INITIAL_ALLOC=5
    compare(
        "heap_realloc",
        &run_unittest(&Config::default(), false, UNITTEST_FILES),
    );
}

#[test]
fn baseline_heap_realloc_max_line() {
    // -DINI_USE_STACK=0 -DINI_MAX_LINE=20 -DINI_ALLOW_REALLOC=1 -DINI_INITIAL_ALLOC=5
    let cfg = Config {
        max_line: 20,
        ..Config::default()
    };
    compare(
        "heap_realloc_max_line",
        &run_unittest(&cfg, false, UNITTEST_FILES),
    );
}

/// Upstream's `unittest_string.c`: same dumper idea, but for
/// `ini_parse_string()` and with its own `parse()` helper.
fn run_unittest_string(cfg: &Config, cases: &[(&str, &[u8])]) -> String {
    let mut dumper = Dumper::new(100);
    dumper.print_lineno = false;
    let mut user = 100;
    for (name, input) in cases {
        dumper.prev_section.clear();
        let code = c_compat::parse_bytes(input, cfg, |event| dumper.event(&event));
        let summary = format!("{name}: e={code} user={}\n", dumper.user);
        dumper.out.push_str(&summary);
        user += 1;
        dumper.user_in = user;
    }
    dumper.out
}

const STRING_CASES: &[(&str, &[u8])] = &[
    ("empty string", b""),
    ("basic", b"[section]\nfoo = bar\nbazz = buzz quxx"),
    ("crlf", b"[section]\r\nhello = world\r\nforty_two = 42\r\n"),
    (
        "long line",
        b"[sec]\nfoo = 01234567890123456789\nbar=4321\n",
    ),
    ("long continued", b"[sec]\nfoo = 0123456789012bix=1234\n"),
    ("error", b"[s]\na=1\nb\nc=3"),
];

#[test]
fn baseline_string() {
    let cfg = Config {
        max_line: 20,
        ..Config::default()
    };
    compare("string", &run_unittest_string(&cfg, STRING_CASES));
}

#[test]
fn baseline_heap_string() {
    // -DINI_USE_STACK=0 -DINI_MAX_LINE=20 -DINI_INITIAL_ALLOC=20
    let cfg = Config {
        max_line: 20,
        ..Config::default()
    };
    compare("heap_string", &run_unittest_string(&cfg, STRING_CASES));
}

/// `unittest_alloc.c` counts allocator calls, which the Rust port has none of.
/// The parse result is the same as with the default line-buffer strategy, so
/// the test checks the parse output and ignores the `ini_malloc`/`ini_free`
/// trace (documented in PORTING.md).
#[test]
fn baseline_alloc_parse_output() {
    let mut dumper = Dumper::new(0);
    dumper.null_checks = false;
    dumper.prev_section.clear();
    let code = c_compat::parse_bytes(
        b"[section]\nfoo = bar\nbazz = buzz quxx",
        &Config::default(),
        |event| dumper.event(&event),
    );
    let summary = format!("basic: e={code}\n");
    dumper.out.push_str(&summary);
    let out = dumper.out;
    let expected = baseline("alloc");
    let expected = String::from_utf8_lossy(&expected);
    let parse_lines: Vec<&str> = expected
        .lines()
        .filter(|line| {
            !(line.starts_with("ini_malloc(")
                || line.starts_with("ini_free(")
                || line.starts_with("ini_realloc("))
        })
        .collect();
    assert_eq!(out, parse_lines.join("\n") + "\n");
}

/// `unittest_file_error.c`: reading a stream that is open for writing only
/// makes the C parser return `-3`.
#[test]
fn baseline_file_error() {
    let path = upstream_tests_dir().join("unittest_file_error.tmp");
    let file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .expect("create write-only temp file");
    let code = c_compat::parse_reader(file, &Config::default(), |_| true);
    std::fs::remove_file(&path).ok();
    // The C test prints "read_error: e=-3 ferror=1"; ferror has no Rust
    // analogue, and -3 is exactly the read-error path, so print it for parity.
    let actual = format!("read_error: e={code} ferror={}\n", i32::from(code == -3));
    compare("file_error", &actual);
}
