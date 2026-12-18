//! C vs Rust benchmark on the same large input.
//!
//! Run with:
//!   cargo run --release --features c-oracle --example bench
//!
//! The C side is the unmodified `upstream/ini.c` (built with -O2 by
//! `build.rs`), parsing with `ini_parse_string_length()`; the Rust side uses
//! the same entry point (`c_compat::parse_bytes`) with the same `Config`. Both
//! count events and add the section/name byte lengths, so the handler work is
//! the same on both sides. Each side takes the best of 5 runs, timed at
//! nanosecond resolution (`Instant` in Rust, `clock_gettime(CLOCK_MONOTONIC)` in C).

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Instant;

use inih_rs::{c_compat, native, Config};

fn generate(lines: usize) -> Vec<u8> {
    let mut out = String::with_capacity(lines * 32);
    out.push_str("; generated benchmark input\n");
    for i in 0..lines {
        match i % 20 {
            0 => out.push_str(&format!("[section_{}]\n", i / 20)),
            1 => out.push_str("; a comment line\n"),
            2 => out.push_str("# another comment\n"),
            3 => out.push_str(&format!("key_{i} = value_{i} ; inline comment\n")),
            4 => out.push_str(&format!("empty_{i} =\n")),
            5 => out.push_str(&format!("colon_{i}: value with spaces\n")),
            6 => out.push_str(&format!("multi_{i} = first line\n        continued line\n")),
            7 => out.push_str(&format!("tabs_{i}\t=\tvalue\t\n")),
            _ => out.push_str(&format!("k{i} = v{i}\n")),
        }
    }
    out.into_bytes()
}

fn best_of<F: FnMut() -> u64>(runs: usize, mut body: F) -> (f64, u64) {
    let mut best = f64::MAX;
    let mut count = 0;
    for _ in 0..runs {
        let start = Instant::now();
        count = body();
        let secs = start.elapsed().as_secs_f64();
        if secs < best {
            best = secs;
        }
    }
    (best, count)
}

fn main() {
    let lines = 200_000;
    let input = generate(lines);
    let mb = input.len() as f64 / (1024.0 * 1024.0);
    let cfg = Config::default();
    println!("input: {lines} generated lines, {:.2} MiB", mb);

    let (rust_secs, rust_count) = best_of(5, || {
        let mut count = 0u64;
        let mut bytes = 0usize;
        let code = c_compat::parse_bytes(&input, &cfg, |event| {
            count += 1;
            bytes += event.section.len() + event.name.map_or(0, |n| n.len());
            true
        });
        assert_eq!(code, 0, "rust parse error");
        assert!(bytes > 0);
        count
    });
    println!(
        "rust c_compat::parse_bytes : {:8.2} ms  {:6.1} MiB/s  {rust_count} events",
        rust_secs * 1000.0,
        mb / rust_secs
    );

    let (native_secs, native_count) = best_of(5, || {
        let doc = native::parse_str(std::str::from_utf8(&input).expect("utf8"));
        assert!(doc.is_ok());
        doc.entries.len() as u64
    });
    println!(
        "rust native::parse_str      : {:8.2} ms  {:6.1} MiB/s  {native_count} events",
        native_secs * 1000.0,
        mb / native_secs
    );
    assert_eq!(
        rust_count, native_count,
        "both Rust APIs see the same events"
    );

    // C oracle: it reads the input once and times the parse itself.
    let oracle = PathBuf::from(env!("INIH_ORACLE_DIR")).join("default");
    let mut child = Command::new(&oracle)
        .arg("bench")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn C oracle");
    {
        use std::io::Write;
        let mut pipe = child.stdin.take().expect("stdin");
        pipe.write_all(&input).expect("write input");
    }
    let output = child.wait_with_output().expect("run C oracle");
    let text = String::from_utf8_lossy(&output.stdout);
    let ns: f64 = text
        .split_whitespace()
        .find_map(|part| part.strip_prefix("ns="))
        .and_then(|value| value.parse().ok())
        .unwrap_or_else(|| panic!("unexpected oracle output: {text}"));
    let c_count: u64 = text
        .split_whitespace()
        .find_map(|part| part.strip_prefix("count="))
        .and_then(|value| value.parse().ok())
        .expect("count");
    let c_secs = ns / 1e9;
    println!(
        "c     inih r63 (-O2)        : {:8.2} ms  {:6.1} MiB/s  {c_count} events",
        c_secs * 1000.0,
        mb / c_secs
    );
    assert_eq!(rust_count, c_count, "C and Rust see the same events");
    println!(
        "rust c_compat / c = {:.2}x, native / c = {:.2}x",
        rust_secs / c_secs,
        native_secs / c_secs
    );
}
