//! One frame per line.
//!
//! A frame is one JSON object followed by `\n`. JSON escapes the newlines inside
//! strings, so a line is always exactly one frame. The reader refuses a line
//! longer than its limit instead of growing without bound.

use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt;
use std::io;
use tokio::io::{AsyncBufRead, AsyncBufReadExt};

/// `value` as one line, newline included.
pub fn encode<T: Serialize>(value: &T) -> Vec<u8> {
    // Serializing these types cannot fail: no maps with non-string keys, no foreign Serialize impls.
    let mut bytes = serde_json::to_vec(value).unwrap_or_default();
    bytes.push(b'\n');
    bytes
}

/// One line (with or without its `\n` / `\r\n`) as a frame.
pub fn decode<T: DeserializeOwned>(line: &[u8]) -> Result<T, serde_json::Error> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    serde_json::from_slice(line)
}

#[derive(Debug)]
pub enum ReadError {
    /// The line passed `limit` bytes before its newline.
    TooLong {
        limit: usize,
    },
    Io(io::Error),
}

impl fmt::Display for ReadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReadError::TooLong { limit } => write!(f, "a line longer than {limit} bytes"),
            ReadError::Io(error) => write!(f, "{error}"),
        }
    }
}

impl std::error::Error for ReadError {}

impl From<io::Error> for ReadError {
    fn from(error: io::Error) -> Self {
        ReadError::Io(error)
    }
}

/// Reads the next line into `buf` (cleared first, newline removed).
///
/// `Ok(true)`: a line is in `buf`. `Ok(false)`: the stream ended; an unfinished
/// last line is dropped. Not cancellation safe: run it in a task of its own,
/// not as one arm of a `select!`.
pub async fn read_line<R: AsyncBufRead + Unpin>(reader: &mut R, buf: &mut Vec<u8>, limit: usize) -> Result<bool, ReadError> {
    buf.clear();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return Ok(false);
        }
        match available.iter().position(|byte| *byte == b'\n') {
            Some(at) => {
                if buf.len() + at > limit {
                    return Err(ReadError::TooLong { limit });
                }
                buf.extend_from_slice(&available[..at]);
                reader.consume(at + 1);
                if buf.last() == Some(&b'\r') {
                    buf.pop();
                }
                return Ok(true);
            }
            None => {
                let taken = available.len();
                if buf.len() + taken > limit {
                    return Err(ReadError::TooLong { limit });
                }
                buf.extend_from_slice(available);
                reader.consume(taken);
            }
        }
    }
}

#[cfg(test)]
mod tests;
