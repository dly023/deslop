//! Broken-pipe-safe stdout/stderr writers shared by CLI handlers.

use std::io::{self, Write};

pub(crate) fn write_out(text: &str) {
    let mut handle = io::stdout().lock();
    match handle.write_all(text.as_bytes()) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => {}
        Err(_) => {}
    }
}

pub(crate) fn write_err(text: &str) {
    let mut handle = io::stderr().lock();
    match handle.write_all(text.as_bytes()) {
        Ok(()) => {}
        Err(err) if err.kind() == io::ErrorKind::BrokenPipe => {}
        Err(_) => {}
    }
}
