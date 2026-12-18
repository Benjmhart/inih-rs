//! Byte-level parsing engine.
//!
//! This is a direct transcription of `ini_parse_stream()` from
//! `upstream/ini.c`, including its quirks: the line buffer is filled like
//! `fgets()`, `strlen()` decides the line length (so an embedded NUL cuts the
//! line short), a too-long line is parsed in truncated form and its tail is
//! thrown away, and only the *first* error line is reported.
//!
//! Everything works on byte slices with indices, so no in-place NUL writing
//! and no raw pointers are needed. The comments quote the C lines being
//! mirrored so a reviewer can compare side by side.

use crate::config::Config;

/// A line source with C `fgets()` semantics.
pub(crate) trait LineReader {
    /// Read at most `buf.len() - 1` bytes into `buf`, stopping after `\n`
    /// (which is stored). Return the number of bytes stored, or `None` at end
    /// of input.
    fn read_line(&mut self, buf: &mut [u8]) -> Option<usize>;
}

/// Receives one `ini_handler` call.
pub(crate) trait Sink {
    /// `name` and `value` are both `None` for a new-section call; only `value`
    /// is `None` for a name without a value. Return false to report an error
    /// (C: handler returned 0).
    fn event(
        &mut self,
        section: &[u8],
        name: Option<&[u8]>,
        value: Option<&[u8]>,
        lineno: u32,
    ) -> bool;
}

/// C `isspace()` in the "C" locale.
fn is_space(b: u8) -> bool {
    matches!(b, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// `ini_strncpy0()`: copy at most `size - 1` bytes and terminate.
fn copy_trunc(dest: &mut Vec<u8>, src: &[u8], size: usize) {
    dest.clear();
    dest.extend_from_slice(&src[..src.len().min(size - 1)]);
}

/// `ini_find_chars_or_comment()`: first index of a char in `chars`, of an
/// inline comment, or the end of the line.
///
/// `inline` is `Some(prefixes)` when inline comments are enabled; a prefix
/// only starts a comment when the previous character was whitespace.
fn find_chars_or_comment(
    line: &[u8],
    from: usize,
    chars: Option<&[u8]>,
    inline: Option<&[u8]>,
) -> usize {
    let mut i = from;
    let mut was_space = false;
    while i < line.len() {
        let c = line[i];
        if let Some(set) = chars {
            if set.contains(&c) {
                break;
            }
        }
        if let Some(prefixes) = inline {
            if was_space && prefixes.contains(&c) {
                break;
            }
        }
        was_space = is_space(c);
        i += 1;
    }
    i
}

/// Parse a stream. Returns 0, or the line number of the first error.
pub(crate) fn parse<R: LineReader + ?Sized, S: Sink>(
    reader: &mut R,
    cfg: &Config,
    sink: &mut S,
) -> i32 {
    cfg.validate();
    let max_line = cfg.max_line;
    let inline = if cfg.inline_comments {
        Some(cfg.inline_comment_prefixes.as_bytes())
    } else {
        None
    };
    let start_prefixes = cfg.start_comment_prefixes.as_bytes();

    // char line[INI_MAX_LINE]; char section[INI_MAX_SECTION] = ""; ...
    let mut line = vec![0u8; max_line];
    let mut abyss = [0u8; 16];
    let mut section: Vec<u8> = Vec::new();
    let mut prev_name: Vec<u8> = Vec::new();
    let mut lineno: u32 = 0;
    let mut error: i32 = 0;

    'lines: while let Some(nbytes) = reader.read_line(&mut line) {
        // offset = strlen(line)
        let offset = match line[..nbytes].iter().position(|&b| b == 0) {
            Some(first_nul) => first_nul,
            None => nbytes,
        };

        lineno += 1;

        // If the line exceeded INI_MAX_LINE bytes, discard till end of line.
        if offset > 0 && offset + 1 == max_line && line[offset - 1] != b'\n' {
            while let Some(n) = reader.read_line(&mut abyss) {
                if error == 0 {
                    error = lineno as i32;
                }
                // abyss_len = strlen(abyss)
                let abyss_len = match abyss[..n].iter().position(|&b| b == 0) {
                    Some(first_nul) => first_nul,
                    None => n,
                };
                if abyss_len > 0 && abyss[abyss_len - 1] == b'\n' {
                    break;
                }
            }
        }

        let mut start = 0usize;
        // BOM check; inih reads start[1] and start[2] past the NUL, but those
        // bytes are never 0xBB/0xBF after a NUL, so the length guard matches.
        if cfg.allow_bom
            && lineno == 1
            && offset >= 3
            && line[0] == 0xEF
            && line[1] == 0xBB
            && line[2] == 0xBF
        {
            start = 3;
        }

        // start = ini_rstrip(ini_lskip(start), line + offset)
        while start < offset && is_space(line[start]) {
            start += 1;
        }
        let mut end = offset;
        while end > start && is_space(line[end - 1]) {
            end -= 1;
        }

        if start >= offset || start_prefixes.contains(&line[start]) {
            // Start-of-line comment. C also lands here for an empty line,
            // because strchr(prefixes, '\0') finds the terminator.
        } else if cfg.multiline && !prev_name.is_empty() && start > 0 {
            // Continuation of the previous name's value.
            let mut vend = find_chars_or_comment(&line[..offset], start, None, inline);
            while vend > start && is_space(line[vend - 1]) {
                vend -= 1;
            }
            let value = &line[start..vend];
            if !sink.event(&section, Some(&prev_name), Some(value), lineno) && error == 0 {
                error = lineno as i32;
            }
        } else if line[start] == b'[' {
            // A "[section]" line.
            let close = find_chars_or_comment(&line[..offset], start + 1, Some(b"]"), inline);
            if close < offset && line[close] == b']' {
                copy_trunc(&mut section, &line[start + 1..close], cfg.max_section);
                prev_name.clear();
                if cfg.call_handler_on_new_section
                    && !sink.event(&section, None, None, lineno)
                    && error == 0
                {
                    error = lineno as i32;
                }
            } else if error == 0 {
                // No ']' found on section line.
                error = lineno as i32;
            }
        } else {
            // Not a comment, must be a name[=:]value pair.
            let sep = find_chars_or_comment(&line[..offset], start, Some(b"=:"), inline);
            if sep < offset && (line[sep] == b'=' || line[sep] == b':') {
                let mut name_end = sep;
                while name_end > start && is_space(line[name_end - 1]) {
                    name_end -= 1;
                }
                let name = &line[start..name_end];
                // value = end + 1; end = find(value); value = lskip(value);
                // rstrip(value, end)
                let comment = find_chars_or_comment(&line[..offset], sep + 1, None, inline);
                let mut value_start = sep + 1;
                while value_start < comment && is_space(line[value_start]) {
                    value_start += 1;
                }
                let mut value_end = comment;
                while value_end > value_start && is_space(line[value_end - 1]) {
                    value_end -= 1;
                }
                let value = &line[value_start..value_end];
                copy_trunc(&mut prev_name, name, cfg.max_name);
                if !sink.event(&section, Some(name), Some(value), lineno) && error == 0 {
                    error = lineno as i32;
                }
            } else if cfg.allow_no_value {
                // No '=' or ':' found on the line.
                let mut name_end = sep;
                while name_end > start && is_space(line[name_end - 1]) {
                    name_end -= 1;
                }
                let name = &line[start..name_end];
                copy_trunc(&mut prev_name, name, cfg.max_name);
                if !sink.event(&section, Some(name), None, lineno) && error == 0 {
                    error = lineno as i32;
                }
            } else if error == 0 {
                error = lineno as i32;
            }
        }

        if cfg.stop_on_first_error && error != 0 {
            break 'lines;
        }
    }

    error
}
