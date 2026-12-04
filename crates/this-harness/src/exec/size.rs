//! Allocation-free JSON sizing. The writer only counts bytes; it performs no I/O.
use super::PipelineError;
use serde::Serialize;
use std::io::{self, Write};

pub(super) fn add(size: &mut usize, bytes: usize, limit: usize) -> Result<(), PipelineError> {
    let next = size.saturating_add(bytes);
    if next > limit {
        return Err(PipelineError::Budget {
            what: "intermediate bytes",
            limit,
        });
    }
    *size = next;
    Ok(())
}

pub(super) fn checked(value: &impl Serialize, limit: usize) -> Result<usize, PipelineError> {
    struct Counter {
        bytes: usize,
        limit: usize,
    }
    impl Write for Counter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.bytes.saturating_add(buf.len()) > self.limit {
                return Err(io::Error::other("intermediate byte budget exceeded"));
            }
            self.bytes += buf.len();
            Ok(buf.len())
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    let mut counter = Counter { bytes: 0, limit };
    serde_json::to_writer(&mut counter, value).map_err(|_| PipelineError::Budget {
        what: "intermediate bytes",
        limit,
    })?;
    Ok(counter.bytes)
}
