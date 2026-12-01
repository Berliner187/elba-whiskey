//! Progress / cancellation hooks for long operations.
use crate::error::cancelled_io;
use std::io::{self, Read, Write};

/// Called with the cumulative number of plaintext bytes processed. Return `false` to cancel.
pub type ProgressFn<'a> = &'a (dyn Fn(u64) -> bool + Sync);

pub(crate) struct CbReader<'a, R> {
    pub inner: R,
    pub cb: ProgressFn<'a>,
    pub n: u64,
}

impl<R: Read> Read for CbReader<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        let k = self.inner.read(b)?;
        self.n += k as u64;
        if !(self.cb)(self.n) {
            return Err(cancelled_io());
        }
        Ok(k)
    }
}

pub(crate) struct CbWriter<'a, W> {
    pub inner: W,
    pub cb: ProgressFn<'a>,
    pub n: u64,
}

impl<W: Write> Write for CbWriter<'_, W> {
    fn write(&mut self, b: &[u8]) -> io::Result<usize> {
        let k = self.inner.write(b)?;
        self.n += k as u64;
        if !(self.cb)(self.n) {
            return Err(cancelled_io());
        }
        Ok(k)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
