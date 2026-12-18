//! Line readers with C `fgets()` semantics.
//!
//! inih feeds its line buffer with `fgets()` for files and with a private
//! string reader for `ini_parse_string()`. Both stop after a newline and never
//! read more than `size - 1` bytes, which the buffer-too-small logic depends
//! on, so both are reproduced here.

use std::io::{self, BufRead};

use crate::engine::LineReader;

/// Reader over a byte slice; mirrors `ini_reader_string()`.
#[derive(Debug)]
pub(crate) struct SliceReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> SliceReader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data, pos: 0 }
    }
}

impl LineReader for SliceReader<'_> {
    fn read_line(&mut self, buf: &mut [u8]) -> Option<usize> {
        // if (ctx_num_left == 0 || num < 2) return NULL;
        if self.pos >= self.data.len() || buf.len() < 2 {
            return None;
        }
        let mut n = 0;
        while n + 1 < buf.len() && self.pos < self.data.len() {
            let c = self.data[self.pos];
            self.pos += 1;
            buf[n] = c;
            n += 1;
            if c == b'\n' {
                break;
            }
        }
        Some(n)
    }
}

/// Reader over any buffered stream; mirrors `fgets()` and records read errors
/// the way `ferror()` does.
#[derive(Debug)]
pub(crate) struct ReaderLineReader<R> {
    inner: R,
    error: Option<io::Error>,
}

impl<R: BufRead> ReaderLineReader<R> {
    pub(crate) fn new(inner: R) -> Self {
        Self { inner, error: None }
    }

    /// Take the first read error, if any.
    pub(crate) fn take_error(&mut self) -> Option<io::Error> {
        self.error.take()
    }
}

impl<R: BufRead> LineReader for ReaderLineReader<R> {
    fn read_line(&mut self, buf: &mut [u8]) -> Option<usize> {
        if buf.len() < 2 {
            return None;
        }
        let mut n = 0usize;
        loop {
            let mut hit_newline = false;
            let mut used = 0usize;
            let mut at_eof = false;
            let mut failed = false;
            {
                match self.inner.fill_buf() {
                    Ok(available) => {
                        if available.is_empty() {
                            at_eof = true;
                        } else {
                            let room = buf.len() - 1 - n;
                            while used < room && used < available.len() {
                                let c = available[used];
                                used += 1;
                                buf[n] = c;
                                n += 1;
                                if c == b'\n' {
                                    hit_newline = true;
                                    break;
                                }
                            }
                        }
                    }
                    Err(e) => {
                        if e.kind() == io::ErrorKind::Interrupted {
                            continue;
                        }
                        self.error = Some(e);
                        failed = true;
                    }
                }
            }
            if failed {
                break;
            }
            if at_eof {
                break;
            }
            self.inner.consume(used);
            if hit_newline || n + 1 >= buf.len() {
                break;
            }
        }
        if n == 0 {
            None
        } else {
            Some(n)
        }
    }
}
