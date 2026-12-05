//! Opcode builders mirroring a small subset of
//! [`io_uring::opcode`](https://docs.rs/io-uring/0.7/io_uring/opcode).
//!
//! Only four ops are exposed: [`Read`], [`Write`], [`Fsync`],
//! [`AsyncCancel`] — the minimum set a typical io_uring consumer
//! actually submits. The ops that work on a file take either a
//! [`Fd`](crate::types::Fd) or a [`Fixed`](crate::types::Fixed) slot. Other opcodes have no builder here; consumers
//! that need them must either teach this module or stop using the
//! simulation.

use std::os::fd::RawFd;

use super::squeue::{Buffer, Entry, OpKind, Transfer};
use super::types::sealed::{Target, UseFixed};
use super::types::FsyncFlags;

/// Read at offset, mirroring [`io_uring::opcode::Read`].
pub struct Read {
    fd: Target,
    ptr: *mut u8,
    len: u32,
    offset: u64,
}

impl Read {
    /// New read SQE for `fd`, target buffer at `ptr` of length `len`.
    pub fn new(fd: impl UseFixed, ptr: *mut u8, len: u32) -> Self {
        Self {
            fd: fd.into(),
            ptr,
            len,
            offset: 0,
        }
    }

    /// Set the file offset. As on Linux, `u64::MAX` (an offset of -1) is
    /// the position the file has when the transfer is submitted. The
    /// transfer leaves the position where it ended, unless the descriptor
    /// is open for direct I/O: what a disk completes later leaves the
    /// position where it was.
    pub fn offset(mut self, off: u64) -> Self {
        self.offset = off;
        self
    }

    /// Finalize into an [`Entry`] ready to push onto the SQ.
    pub fn build(self) -> Entry {
        let buffer = Buffer::Read(self.ptr);
        let (fd, fixed) = target(self.fd);
        Transfer::entry(fd, self.offset, self.len, buffer).fixed(fixed)
    }
}

/// Write at offset, mirroring [`io_uring::opcode::Write`].
pub struct Write {
    fd: Target,
    ptr: *const u8,
    len: u32,
    offset: u64,
}

impl Write {
    /// New write SQE for `fd`, source buffer at `ptr` of length `len`.
    pub fn new(fd: impl UseFixed, ptr: *const u8, len: u32) -> Self {
        Self {
            fd: fd.into(),
            ptr,
            len,
            offset: 0,
        }
    }

    /// Set the file offset. As on Linux, `u64::MAX` (an offset of -1) is
    /// the position the file has when the transfer is submitted. The
    /// transfer leaves the position where it ended, unless the descriptor
    /// is open for direct I/O: what a disk completes later leaves the
    /// position where it was.
    pub fn offset(mut self, off: u64) -> Self {
        self.offset = off;
        self
    }

    /// Finalize into an [`Entry`] ready to push onto the SQ.
    pub fn build(self) -> Entry {
        let buffer = Buffer::Write(self.ptr);
        let (fd, fixed) = target(self.fd);
        Transfer::entry(fd, self.offset, self.len, buffer).fixed(fixed)
    }
}

/// `fsync(2)` SQE, mirroring [`io_uring::opcode::Fsync`].
pub struct Fsync {
    fd: Target,
    flags: FsyncFlags,
}

impl Fsync {
    /// New fsync SQE for `fd`. Sync a whole file; a byte range is not
    /// modeled.
    pub fn new(fd: impl UseFixed) -> Self {
        Self {
            fd: fd.into(),
            flags: FsyncFlags::empty(),
        }
    }

    /// Set [`FsyncFlags::DATASYNC`] for `fdatasync(2)` semantics: the data
    /// of the file becomes durable, but its attributes may stay pending.
    pub fn flags(mut self, flags: FsyncFlags) -> Self {
        self.flags = flags;
        self
    }

    /// Finalize into an [`Entry`] ready to push onto the SQ.
    pub fn build(self) -> Entry {
        let (fd, fixed) = target(self.fd);
        let data_only = self.flags.contains(FsyncFlags::DATASYNC);
        Entry::new(OpKind::Fsync { fd, data_only }).fixed(fixed)
    }
}

/// The descriptor or slot number an opcode carries, and whether it is a slot.
fn target(target: Target) -> (RawFd, bool) {
    match target {
        Target::Fd(fd) => (fd, false),
        // A slot number past what a descriptor can hold has no file behind
        // it, so it carries as an index that no table has.
        Target::Fixed(slot) => (i32::try_from(slot).unwrap_or(-1), true),
    }
}

/// `IORING_OP_ASYNC_CANCEL`, mirroring [`io_uring::opcode::AsyncCancel`].
///
/// The simulation matches by the `user_data` of an in-flight op.
/// Targeting a fd or any other kernel match-mode is not modeled.
pub struct AsyncCancel {
    target: u64,
}

impl AsyncCancel {
    /// Build a cancel for the SQE whose CQE will carry `user_data`.
    pub fn new(user_data: u64) -> Self {
        Self { target: user_data }
    }

    /// Finalize into an [`Entry`] ready to push onto the SQ.
    pub fn build(self) -> Entry {
        let target_user_data = self.target;
        Entry::new(OpKind::AsyncCancel { target_user_data })
    }
}
