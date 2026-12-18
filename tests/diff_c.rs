//! Differential tests: the Rust port against the C original.
//!
//! `build.rs` compiles `upstream/ini.c` once per inih configuration into a
//! small dump program (`tests/support/c_oracle.c`). These tests feed the same
//! bytes to both parsers and compare the event stream, including line numbers
//! and the error code, byte for byte.
//!
//! Run with: `cargo test --features c-oracle`. Without that feature this test
//! crate is empty, so a plain `cargo test` needs no C compiler.
#![cfg(feature = "c-oracle")]
#![forbid(unsafe_code)]

mod support;

use support::{run_oracle, rust_dump, rust_dump_reader, upstream_ini_files, variant_configs};

/// Inputs that poke every branch and every quirk of the C parser.
fn edge_cases() -> Vec<(&'static str, Vec<u8>)> {
    let long199 = {
        let mut v = b"key = ".to_vec();
        v.extend(std::iter::repeat(b'v').take(199 - 6));
        v.push(b'\n');
        v
    };
    let long200 = {
        let mut v = b"key = ".to_vec();
        v.extend(std::iter::repeat(b'v').take(200 - 6));
        v.push(b'\n');
        v
    };
    let long400 = {
        let mut v = b"key = ".to_vec();
        v.extend(std::iter::repeat(b'v').take(400));
        v.push(b'\n');
        v.push(b'x');
        v.push(b'=');
        v.push(b'1');
        v.push(b'\n');
        v
    };
    let long_at_eof_no_newline = std::iter::repeat(b'y').take(250).collect::<Vec<u8>>();
    let long_exactly_eof = {
        let mut v = std::iter::repeat(b'z').take(199).collect::<Vec<u8>>();
        v.truncate(199);
        v
    };

    vec![
        ("empty", b"".to_vec()),
        ("only newlines", b"\n\n\n".to_vec()),
        ("basic", b"[s]\na=1\nb : 2\n".to_vec()),
        ("crlf", b"[s]\r\na=1\r\nb=2\r\n".to_vec()),
        ("cr only", b"[s]\ra=1\r".to_vec()),
        (
            "tabs and vtab",
            b"[s]\n\ta\t=\t1\t\n\x0bkey=val\x0b\n".to_vec(),
        ),
        ("form feed", b"a\x0c=b\x0c\n".to_vec()),
        ("bom only", b"\xEF\xBB\xBF".to_vec()),
        ("bom and section", b"\xEF\xBB\xBF[s]\na=1\n".to_vec()),
        ("bom truncated at eof", b"\xEF\xBB".to_vec()),
        ("bom halfway", b"x\n\xEF\xBB\xBF[s]\na=1\n".to_vec()),
        ("bom then whitespace line", b"\xEF\xBB\xBF   a=1\n".to_vec()),
        ("section no close", b"[unclosed\na=1\n".to_vec()),
        ("section empty", b"[]\na=1\n".to_vec()),
        ("section spaces", b"[  spaced  ]\na=1\n".to_vec()),
        ("section junk after", b"[s] junk here\na=1\n".to_vec()),
        ("section inline comment", b"[s ; nope]\na=1\n".to_vec()),
        ("section over max", {
            let mut v = b"[".to_vec();
            v.extend(std::iter::repeat(b'S').take(80));
            v.extend_from_slice(b"]\nkey=1\n");
            v
        }),
        ("section multibyte truncation", {
            let mut v = b"[".to_vec();
            v.extend(std::iter::repeat(b'a').take(48));
            v.extend_from_slice("éé".as_bytes());
            v.extend_from_slice(b"]\nkey=1\n");
            v
        }),
        ("name over max", {
            let mut v = Vec::new();
            v.extend(std::iter::repeat(b'n').take(80));
            v.extend_from_slice(b" = 1\n  cont\n");
            v
        }),
        ("name only", b"justaname\n".to_vec()),
        (
            "name only after error",
            b"[s]\nbad line here\ngood=1\n".to_vec(),
        ),
        ("equals first", b"=value\n".to_vec()),
        ("empty value", b"k=\n".to_vec()),
        ("empty name", b" = value\n".to_vec()),
        ("colon value with equals", b"k: a=b\n".to_vec()),
        ("value with semicolon no space", b"k=a;b\n".to_vec()),
        ("value with semicolon space", b"k=a ;b\n".to_vec()),
        ("value only comment", b"k=  ; only a comment\n".to_vec()),
        ("hash inline", b"k=a #b\n".to_vec()),
        ("name with semicolon", b"te;st = 1 ; comment\n".to_vec()),
        (
            "name with semicolon and equals after",
            b"te ; st = 1\n".to_vec(),
        ),
        ("comment line", b"; c\n# c\n   ; c\n".to_vec()),
        (
            "multiline continuation",
            b"[s]\nk = a\n   b\n\tc\n".to_vec(),
        ),
        ("multiline with comment", b"[s]\nk = a\n   b ; c\n".to_vec()),
        (
            "multiline blank then value",
            b"[s]\nk = a\n\n   b\n".to_vec(),
        ),
        ("multiline after section", b"[s]\n   orphan\n".to_vec()),
        ("reject value", b"[s]\nk = REJECT\nafter = 1\n".to_vec()),
        ("nul in line", b"[s]\na=1\x00junk\nb=2\n".to_vec()),
        ("nul at start", b"\x00a=1\nb=2\n".to_vec()),
        ("nul only", b"\x00\n".to_vec()),
        ("long 199", long199),
        ("long 200", long200),
        ("long 400", long400),
        ("long at eof without newline", long_at_eof_no_newline),
        ("long exactly eof", long_exactly_eof),
        ("long section line", {
            let mut v = b"[".to_vec();
            v.extend(std::iter::repeat(b'S').take(260));
            v.extend_from_slice(b"]\nkey=1\n");
            v
        }),
        ("non utf8 bytes", b"[s]\nk=\xff\xfe\n".to_vec()),
        ("high bytes as space", b"[s]\nk=\xc2\xa0x\n".to_vec()),
    ]
}

/// `ini_parse_file()` path: Rust reads through a `fgets`-style reader.
#[test]
fn diff_upstream_inputs() {
    let files = upstream_ini_files();
    assert!(!files.is_empty(), "no upstream *.ini files found");
    for (variant, cfg) in variant_configs() {
        for (name, bytes) in &files {
            let expected = run_oracle(variant, &["dump"], bytes);
            let actual = rust_dump_reader(&cfg, bytes);
            assert_eq!(
                String::from_utf8_lossy(&expected),
                actual,
                "variant {variant}, upstream file {name}"
            );
        }
    }
}

#[test]
fn diff_edge_cases_file_path() {
    for (variant, cfg) in variant_configs() {
        for (name, bytes) in edge_cases() {
            let expected = run_oracle(variant, &["dump"], &bytes);
            let actual = rust_dump_reader(&cfg, &bytes);
            assert_eq!(
                String::from_utf8_lossy(&expected),
                actual,
                "variant {variant}, case {name}"
            );
        }
    }
}

/// `ini_parse_string_length()` path: Rust uses the slice reader.
#[test]
fn diff_edge_cases_string_path() {
    for (variant, cfg) in variant_configs() {
        for (name, bytes) in edge_cases() {
            let expected = run_oracle(variant, &["dumpstr"], &bytes);
            let actual = rust_dump(&cfg, &bytes);
            assert_eq!(
                String::from_utf8_lossy(&expected),
                actual,
                "variant {variant}, string case {name}"
            );
        }
    }
}

/// `ini_parse()` itself: open error `-1`, read error `-3`, and normal parse.
#[test]
fn diff_file_api() {
    use inih_rs::c_compat;

    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("inih-rs-diff");
    std::fs::create_dir_all(&dir).expect("create temp dir");
    let ini = dir.join("normal.ini");
    std::fs::write(&ini, b"[s]\na = 1\n").expect("write temp ini");

    // Missing file: C returns -1.
    let missing = dir.join("does-not-exist.ini");
    let expected = run_oracle("default", &["file", missing.to_str().unwrap()], b"");
    let actual = c_compat::parse_file(&missing, &inih_rs::Config::default(), |_| true);
    assert_eq!(String::from_utf8_lossy(&expected), format!("R {actual}\n"));
    assert_eq!(actual, c_compat::ERR_OPEN);

    // A directory opens but cannot be read: C returns -3.
    let expected = run_oracle("default", &["file", dir.to_str().unwrap()], b"");
    let actual = c_compat::parse_file(&dir, &inih_rs::Config::default(), |_| true);
    assert_eq!(String::from_utf8_lossy(&expected), format!("R {actual}\n"));
    assert_eq!(actual, c_compat::ERR_READ);

    // A real file gives the same events as the stdin path.
    let expected = run_oracle("default", &["file", ini.to_str().unwrap()], b"");
    let bytes = std::fs::read(&ini).expect("read temp ini");
    let actual = rust_dump_reader(&inih_rs::Config::default(), &bytes);
    assert_eq!(String::from_utf8_lossy(&expected), actual);
    assert_eq!(actual, "E 1:73 1:61 1:31 2\nR 0\n");
}
