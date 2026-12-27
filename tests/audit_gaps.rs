//! Differential tests closing the gaps found during the audit of the existing
//! test suite.
//!
//! Run with: `cargo test --features c-oracle`. Without that feature this test
//! crate is empty, so a plain `cargo test` needs no C compiler. When
//! `c-oracle` is enabled, it compiles and runs the unmodified `upstream/ini.c`
//! oracle and fails loudly if the C compiler is missing or any oracle
//! invocation fails.
#![cfg(feature = "c-oracle")]
#![forbid(unsafe_code)]

#[path = "support/audit.rs"]
mod audit;

use std::path::PathBuf;

use audit::{
    all_upstream_ini_files, all_variants, assert_native_matches_c, hex_encode, run_oracle,
    rust_dump_bytes, rust_dump_file, rust_dump_reader, rust_dump_str,
};
use inih_rs::c_compat;
use inih_rs::native;
use inih_rs::Config;

fn temp_dir(tag: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("audit-gaps-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("create temp dir");
    dir
}

/// Closes gap 2: compare ALL 14 upstream `.ini` files (12 in `upstream/tests/`,
/// `upstream/examples/test.ini`, and `upstream/fuzzing/testcases/case1.ini`)
/// against the live C oracle on both `parse_bytes` (`ini_parse_string_length`)
/// and `parse_reader` (`ini_parse_file`) across all 19 configurations.
#[test]
fn all_upstream_ini_files_both_paths() {
    let files = all_upstream_ini_files();
    assert_eq!(files.len(), 14, "expected 14 upstream .ini files");

    for variant in all_variants() {
        for (name, bytes) in &files {
            let expected_str = run_oracle(variant.name, &["dumpstr"], bytes);
            let actual_str = rust_dump_bytes(&variant.cfg, bytes, true);
            assert_eq!(
                actual_str,
                expected_str,
                "variant={} file={name} path=parse_bytes hex={}",
                variant.name,
                hex_encode(bytes)
            );

            let expected_file = run_oracle(variant.name, &["dump"], bytes);
            let actual_file = rust_dump_reader(&variant.cfg, bytes, true);
            assert_eq!(
                actual_file,
                expected_file,
                "variant={} file={name} path=parse_reader hex={}",
                variant.name,
                hex_encode(bytes)
            );
        }
    }
}

/// Closes gap 3: verify `c_compat::parse_file` full event streams (not just
/// return codes) plus open/read error codes against C `ini_parse()`.
#[test]
fn c_compat_parse_file_events_and_errors() {
    let dir = temp_dir("file-api");
    let cases: &[(&str, &[u8])] = &[
        (
            "multiline_and_comments.ini",
            b"\xef\xbb\xbf; top\n[s]\nk = v1 ; note\n  v2\nflag\n",
        ),
        (
            "reject_and_continue.ini",
            b"[s]\na=1\nb=REJECT\nc=3\n[REJECT_SEC]\nd=4\n",
        ),
        ("non_utf8.ini", b"[s]\nk=\xff\xfe\x00tail\na=2\n"),
    ];

    for variant in all_variants() {
        let missing = dir.join("missing.ini");
        let missing_path = missing.to_str().expect("utf8 path");
        let expected_missing = run_oracle(variant.name, &["file", missing_path], b"");
        let actual_missing = rust_dump_file(&variant.cfg, &missing, true);
        assert_eq!(
            actual_missing, expected_missing,
            "variant={} missing file",
            variant.name
        );
        assert_eq!(actual_missing, format!("R {}\n", c_compat::ERR_OPEN));

        let dir_path = dir.to_str().expect("utf8 path");
        let expected_dir = run_oracle(variant.name, &["file", dir_path], b"");
        let actual_dir = rust_dump_file(&variant.cfg, &dir, true);
        assert_eq!(
            actual_dir, expected_dir,
            "variant={} directory read error",
            variant.name
        );
        assert_eq!(actual_dir, format!("R {}\n", c_compat::ERR_READ));

        for (filename, content) in cases {
            let path = dir.join(filename);
            std::fs::write(&path, content).expect("write test ini");
            let path_str = path.to_str().expect("utf8 path");
            let expected = run_oracle(variant.name, &["file", path_str], b"");
            let actual = rust_dump_file(&variant.cfg, &path, true);
            assert_eq!(actual, expected, "variant={} file={filename}", variant.name);
        }
    }
}

/// Closes gap 4: verify `c_compat::parse_str` against live C
/// `ini_parse_string_length()` across all 19 configurations.
#[test]
fn c_compat_parse_str_matches_c() {
    let long_line = format!("k={}\nnext=1\n", "v".repeat(220));
    let utf8_trunc = format!("[{}éé]\na=1\n", "a".repeat(48));
    let inputs: Vec<(&str, &str)> = vec![
        ("empty", ""),
        ("basic", "[s]\na=1\nb: 2  ; note\n"),
        ("bom", "\u{feff}[s]\nk=v\n"),
        ("embedded_nul", "[s]\na=1\0junk\nb=2\n"),
        ("multiline", "[s]\nk=one\n  two\n\tthree ; c\n"),
        ("no_value", "[s]\nflag\nREJECT_NAME\n"),
        ("reject_value", "[s]\nk=REJECT\nafter=1\n"),
        ("reject_section", "[REJECT_SEC]\nk=1\n"),
        ("long_line", &long_line),
        ("utf8_trunc", &utf8_trunc),
    ];

    for variant in all_variants() {
        for (name, text) in &inputs {
            let expected = run_oracle(variant.name, &["dumpstr"], text.as_bytes());
            let actual = rust_dump_str(&variant.cfg, text, true);
            assert_eq!(actual, expected, "variant={} case={name}", variant.name);
        }
    }
}

/// Closes gap 5: compare every `native::*` entry point directly against the
/// live C oracle (`*_ok` always-accepting handler mode).
#[test]
fn native_api_all_entry_points_match_c() {
    let dir = temp_dir("native-api");
    let files = all_upstream_ini_files();
    let variants = all_variants();
    let checked = [
        "default",
        "novalue",
        "newsection",
        "stopfirst",
        "maxline20",
        "trunc8",
        "combo_all",
    ];

    for variant in variants.iter().filter(|v| checked.contains(&v.name)) {
        for (name, bytes) in &files {
            let c_dump = run_oracle(variant.name, &["dump_ok"], bytes);
            let doc =
                native::parse_reader_with(std::io::Cursor::new(bytes.as_slice()), &variant.cfg)
                    .expect("in-memory read cannot fail");
            assert_native_matches_c(
                &doc,
                &c_dump,
                &format!(
                    "native::parse_reader_with variant={} file={name}",
                    variant.name
                ),
            );

            let path = dir.join(name.replace('/', "_"));
            std::fs::write(&path, bytes).expect("write temp file");
            let c_file = run_oracle(variant.name, &["file_ok", path.to_str().unwrap()], b"");
            let doc_file = native::parse_file_with(&path, &variant.cfg).expect("read temp file");
            assert_native_matches_c(
                &doc_file,
                &c_file,
                &format!(
                    "native::parse_file_with variant={} file={name}",
                    variant.name
                ),
            );

            if variant.name == "default" {
                let doc_default_reader =
                    native::parse_reader(std::io::Cursor::new(bytes.as_slice()))
                        .expect("in-memory read");
                assert_native_matches_c(
                    &doc_default_reader,
                    &c_dump,
                    &format!("native::parse_reader file={name}"),
                );
                let doc_default_file = native::parse_file(&path).expect("read temp file");
                assert_native_matches_c(
                    &doc_default_file,
                    &c_file,
                    &format!("native::parse_file file={name}"),
                );
            }

            if let Ok(text) = std::str::from_utf8(bytes) {
                let c_str = run_oracle(variant.name, &["dumpstr_ok"], bytes);
                let doc_str = native::parse_str_with(text, &variant.cfg);
                assert_native_matches_c(
                    &doc_str,
                    &c_str,
                    &format!(
                        "native::parse_str_with variant={} file={name}",
                        variant.name
                    ),
                );
                if variant.name == "default" {
                    let doc_default_str = native::parse_str(text);
                    assert_native_matches_c(
                        &doc_default_str,
                        &c_str,
                        &format!("native::parse_str file={name}"),
                    );
                }
            }
        }
    }

    // Also exercise non-UTF-8 bytes via parse_reader_with / parse_file_with.
    let raw = b"[s\xff]\nk\xfe = v\x80\x81\n".to_vec();
    let c_raw = run_oracle("default", &["dump_ok"], &raw);
    let doc_raw =
        native::parse_reader_with(std::io::Cursor::new(raw.as_slice()), &Config::default())
            .expect("read raw bytes");
    assert_native_matches_c(&doc_raw, &c_raw, "native::parse_reader_with non-utf8");
}

/// Closes gap 7: verify previously untested `Config` options and boundary sizes
/// directly against C on both `parse_bytes` and `parse_reader`.
#[test]
fn untested_config_options_match_c() {
    let target_variants = [
        "start_semi",
        "start_empty",
        "start_custom",
        "inline_empty",
        "maxsec1",
        "maxline3",
        "maxline4",
        "combo_all",
    ];
    let inputs: &[(&str, &[u8])] = &[
        ("hash_and_bang", b"# hash\n! bang\n; semi\n[s]\nk=1\n"),
        (
            "empty_start_prefixes",
            b"; not comment = 1\n# also = 2\n\n[s]\na=b\n",
        ),
        (
            "inline_comment_chars",
            b"[s]\na = 1 ; s\nb = 2 # h\nc = 3 ! b\n",
        ),
        ("bom_short_line", b"\xef\xbb\xbf[s]\na=1\n"),
        ("bom_exact_3", b"\xef\xbb\xbf"),
        ("bom_plus_nl", b"\xef\xbb\xbf\n"),
        ("section_and_cont", b"[abcdef]\nname=1\n  cont\n"),
        ("no_value_and_err", b"[s]\nflag\nbad\n  cont\n[z]\nx=1\n"),
        ("embedded_nul", b"\xef\xbb\x00\xbf\na=1\0b\nc=2\n"),
    ];

    for variant in all_variants()
        .into_iter()
        .filter(|v| target_variants.contains(&v.name))
    {
        for (name, bytes) in inputs {
            let exp_str = run_oracle(variant.name, &["dumpstr"], bytes);
            let act_str = rust_dump_bytes(&variant.cfg, bytes, true);
            assert_eq!(
                act_str, exp_str,
                "variant={} case={name} path=parse_bytes",
                variant.name
            );

            let exp_file = run_oracle(variant.name, &["dump"], bytes);
            let act_file = rust_dump_reader(&variant.cfg, bytes, true);
            assert_eq!(
                act_file, exp_file,
                "variant={} case={name} path=parse_reader",
                variant.name
            );
        }
    }
}

/// Closes gap 8: test handler rejection at all 4 handler call sites in
/// `engine.rs` (new section, name=value, continuation, no-value), both with
/// and without `stop_on_first_error`.
#[test]
fn handler_rejection_all_four_sites_match_c() {
    let cases: &[(&str, &[u8])] = &[
        ("reject_new_section", b"[REJECT_SEC]\na=1\n[ok]\nb=2\n"),
        ("reject_no_value", b"[s]\nREJECT_NAME\nafter=1\n"),
        ("reject_pair_value", b"[s]\nk=REJECT\nafter=1\n"),
        (
            "reject_continuation",
            b"[s]\nk=first\n  REJECT\n  third\nafter=1\n",
        ),
        (
            "reject_pair_name",
            b"[s]\nREJECT_NAME=ok\n  cont\nafter=1\n",
        ),
    ];

    let variants = ["default", "stopfirst", "novalue", "newsection", "combo_all"];
    for variant in all_variants()
        .into_iter()
        .filter(|v| variants.contains(&v.name))
    {
        for (name, bytes) in cases {
            let exp_str = run_oracle(variant.name, &["dumpstr"], bytes);
            let act_str = rust_dump_bytes(&variant.cfg, bytes, true);
            assert_eq!(
                act_str, exp_str,
                "variant={} case={name} path=parse_bytes",
                variant.name
            );

            let exp_file = run_oracle(variant.name, &["dump"], bytes);
            let act_file = rust_dump_reader(&variant.cfg, bytes, true);
            assert_eq!(
                act_file, exp_file,
                "variant={} case={name} path=parse_reader",
                variant.name
            );
        }
    }
}

/// Closes gap 5 (differences/quirks) and gap 9 (live C check of string cases).
#[test]
fn documented_differences_and_string_cases_against_live_c() {
    // 1. Truncated UTF-8 section.
    let mut trunc = b"[".to_vec();
    trunc.extend(std::iter::repeat(b'a').take(48));
    trunc.extend_from_slice("éé".as_bytes());
    trunc.extend_from_slice(b"]\nk=1\n");
    let c_trunc = run_oracle("default", &["dumpstr"], &trunc);
    assert_eq!(rust_dump_bytes(&Config::default(), &trunc, true), c_trunc);
    let c_trunc_ok = run_oracle("default", &["dumpstr_ok"], &trunc);
    let doc_trunc = native::parse_str(std::str::from_utf8(&trunc).unwrap());
    assert_native_matches_c(&doc_trunc, &c_trunc_ok, "truncated utf8 section");

    // 2. Long line at EOF quirk (199 vs 200 bytes).
    let fills = format!("k={}", "v".repeat(197));
    let one_more = format!("k={}", "v".repeat(198));
    for (label, text) in [("fills_199", &fills), ("over_200", &one_more)] {
        let c_out = run_oracle("default", &["dumpstr_ok"], text.as_bytes());
        assert_eq!(
            rust_dump_str(&Config::default(), text, false),
            c_out,
            "{label}"
        );
        assert_native_matches_c(&native::parse_str(text), &c_out, label);
    }

    // 3. New-section events: C emits them, native skips them while keeping pairs.
    let ns_input = b"[a]\nk=1\n[b]\nj=2\n";
    let ns_cfg = Config {
        call_handler_on_new_section: true,
        ..Config::default()
    };
    let c_ns = run_oracle("newsection", &["dumpstr_ok"], ns_input);
    assert_eq!(rust_dump_bytes(&ns_cfg, ns_input, false), c_ns);
    assert_native_matches_c(
        &native::parse_str_with(std::str::from_utf8(ns_input).unwrap(), &ns_cfg),
        &c_ns,
        "new section events",
    );

    // 4. Live C check of upstream unittest_string.c cases (max_line=20).
    let string_cfg = Config {
        max_line: 20,
        ..Config::default()
    };
    let string_cases: &[(&str, &[u8])] = &[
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
    for (name, bytes) in string_cases {
        let c_out = run_oracle("maxline20", &["dumpstr"], bytes);
        let r_out = rust_dump_bytes(&string_cfg, bytes, true);
        assert_eq!(r_out, c_out, "unittest_string case {name}");
    }
}

struct FailingReader {
    chunks: Vec<std::io::Result<Vec<u8>>>,
    pos: usize,
    polls_after_error: usize,
    saw_error: bool,
}

impl FailingReader {
    fn new(chunks: Vec<std::io::Result<Vec<u8>>>) -> Self {
        Self {
            chunks,
            pos: 0,
            polls_after_error: 0,
            saw_error: false,
        }
    }
}

impl std::io::Read for FailingReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.saw_error {
            self.polls_after_error += 1;
        }
        if self.pos >= self.chunks.len() {
            return Ok(0);
        }
        match &self.chunks[self.pos] {
            Ok(data) => {
                let n = data.len().min(buf.len());
                buf[..n].copy_from_slice(&data[..n]);
                self.pos += 1;
                Ok(n)
            }
            Err(err) => {
                self.saw_error = true;
                self.pos += 1;
                Err(std::io::Error::new(err.kind(), err.to_string()))
            }
        }
    }
}

/// Regression test for mid-line I/O read errors in `ReaderLineReader`:
/// match C `fgets()`/`ini_parse_file()` behaviour by discarding a partial line
/// interrupted by a read error and stopping after the first error.
#[test]
fn midline_read_error_matches_c_fgets() {
    use std::fmt::Write as _;
    use std::io::{Error, ErrorKind};

    // Case A: partial line bytes followed by EIO then a second error.
    let prefix = b"[s]\na=1".to_vec();
    let c_out = run_oracle("default", &["cookie_err"], &prefix);
    assert_eq!(c_out, "R -3\n");

    let mut actual = String::new();
    let reader_a = FailingReader::new(vec![
        Ok(prefix.clone()),
        Err(Error::new(ErrorKind::Other, "eio")),
        Err(Error::new(ErrorKind::BrokenPipe, "second")),
    ]);
    let code = c_compat::parse_reader(reader_a, &Config::default(), |event| {
        let _ = writeln!(
            actual,
            "E {}:{} {}:{} {}:{} {}",
            event.section.len(),
            hex_encode(event.section),
            event.name.map_or(0, |n| n.len()),
            event.name.map_or_else(String::new, hex_encode),
            event.value.map_or(0, |v| v.len()),
            event.value.map_or_else(String::new, hex_encode),
            event.lineno
        );
        true
    });
    let _ = writeln!(actual, "R {code}");
    assert_eq!(actual, c_out, "mid-line read error must match C fgets()");

    let mut native_reader = FailingReader::new(vec![
        Ok(prefix),
        Err(Error::new(ErrorKind::Other, "eio")),
        Err(Error::new(ErrorKind::BrokenPipe, "second")),
    ]);
    let err = native::parse_reader_with(&mut native_reader, &Config::default())
        .expect_err("mid-line read error must return Err");
    assert_eq!(
        err.kind(),
        ErrorKind::Other,
        "must preserve the first read error"
    );
    assert_eq!(
        native_reader.polls_after_error, 0,
        "reader must not be polled again after returning a read error"
    );

    // Case B: full line buffer (19 bytes for max_line=20, no newline), then EIO
    // while draining the abyss tail.
    let full_buf = b"k=01234567890123456".to_vec();
    let max20 = Config {
        max_line: 20,
        ..Config::default()
    };
    let c_abyss = run_oracle("maxline20", &["cookie_err"], &full_buf);
    let mut actual_abyss = String::new();
    let reader_b = FailingReader::new(vec![Ok(full_buf), Err(Error::new(ErrorKind::Other, "eio"))]);
    let code_b = c_compat::parse_reader(reader_b, &max20, |event| {
        let _ = writeln!(
            actual_abyss,
            "E {}:{} {}:{} {}:{} {}",
            event.section.len(),
            hex_encode(event.section),
            event.name.map_or(0, |n| n.len()),
            event.name.map_or_else(String::new, hex_encode),
            event.value.map_or(0, |v| v.len()),
            event.value.map_or_else(String::new, hex_encode),
            event.lineno
        );
        true
    });
    let _ = writeln!(actual_abyss, "R {code_b}");
    assert_eq!(
        actual_abyss, c_abyss,
        "abyss read error must match C fgets()"
    );
}
