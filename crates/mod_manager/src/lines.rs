//! Messages that come as one line each, from an AI app, the launcher or kjk
//! Studio. A line has a limit, so that a program that never ends its line does
//! not fill the memory of kjk.

use std::io::{self, BufRead, ErrorKind, Read as _};

/// The most bytes that one line has.
pub const LINE_BYTES: usize = 16 * 1024 * 1024;

/// The lines of an input, without their ends. A line that is too long and a
/// line that is not UTF-8 are errors of the kind `InvalidData`. The input ends
/// there, because nobody knows where the next message begins.
pub(crate) struct Lines<R>(pub(crate) R);

impl<R: BufRead> Iterator for Lines<R> {
    type Item = io::Result<String>;

    fn next(&mut self) -> Option<io::Result<String>> {
        let mut line = Vec::new();
        let most = LINE_BYTES as u64 + 1;
        match (&mut self.0).take(most).read_until(b'\n', &mut line) {
            Ok(0) => None,
            Ok(_) => Some(text(line)),
            Err(why) => Some(Err(why)),
        }
    }
}

fn text(mut line: Vec<u8>) -> io::Result<String> {
    if line.last() == Some(&b'\n') {
        line.pop();
        if line.last() == Some(&b'\r') {
            line.pop();
        }
    } else if line.len() > LINE_BYTES {
        return Err(io::Error::new(
            ErrorKind::InvalidData,
            "A message is longer than 16 MB.",
        ));
    }
    String::from_utf8(line)
        .map_err(|_| io::Error::new(ErrorKind::InvalidData, "A message is not UTF-8 text."))
}

/// What to tell a program whose message kjk cannot read, before the connection
/// ends. A connection that broke hears nothing.
pub(crate) fn unreadable(why: &io::Error) -> Option<String> {
    (why.kind() == ErrorKind::InvalidData).then(|| format!("{why} The connection ends."))
}
