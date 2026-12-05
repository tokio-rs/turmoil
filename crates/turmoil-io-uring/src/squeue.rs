//! Submission queue types mirroring [`io_uring::squeue`](https://docs.rs/io-uring/0.7/io_uring/squeue).

// Without the runtime, SQEs can be built but are never dispatched.
#![cfg_attr(not(feature = "fs"), allow(dead_code))]

#[cfg(feature = "fs")]
use crate::host::RingId;
use std::os::fd::RawFd;

/// Sealed trait selecting between [`Entry`] (default) and the larger
/// `Entry128` shape exposed by the real crate. Only `Entry` is
/// implemented in the simulation.
pub trait EntryMarker: private::Sealed + Sized {}

/// One submission queue entry. Built by [`crate::opcode`]
/// builders and pushed onto a [`SubmissionQueue`].
///
/// The simulation does not preserve the kernel's wire layout — the
/// fields are whatever the simulation needs to execute the op at
/// completion time. Source-level compatibility is preserved: every
/// method the real crate's `Entry` exposes (currently `user_data`,
/// `flags`) returns `Entry` and is chainable.
#[derive(Clone, Debug)]
pub struct Entry {
    pub(crate) op: OpKind,
    pub(crate) user_data: u64,
    pub(crate) flags: Flags,
    /// Whether the descriptor of the op is a slot of the registered files.
    pub(crate) fixed: bool,
}

impl Entry {
    pub(crate) fn new(op: OpKind) -> Self {
        Self {
            op,
            user_data: 0,
            flags: Flags::empty(),
            fixed: false,
        }
    }

    pub(crate) fn fixed(mut self, fixed: bool) -> Self {
        self.fixed = fixed;
        self
    }

    /// Whether the op names a slot of the registered files rather than a
    /// descriptor. Setting `IOSQE_FIXED_FILE` by hand does the same as
    /// building the op from a [`Fixed`](crate::types::Fixed).
    pub(crate) fn uses_fixed_file(&self) -> bool {
        self.fixed || self.flags.contains(Flags::FIXED_FILE)
    }

    /// Replace the `user_data` tag posted in the resulting CQE.
    pub fn user_data(mut self, ud: u64) -> Self {
        self.user_data = ud;
        self
    }

    /// Replace the per-op flags. Most flags are rejected at submit time
    /// (see module docs); `ASYNC` is accepted as a no-op.
    pub fn flags(mut self, f: Flags) -> Self {
        self.flags = f;
        self
    }
}

impl EntryMarker for Entry {}

/// Per-SQE flags. Mirrors `IOSQE_*`.
#[derive(Copy, Clone, Default, Debug, Eq, PartialEq)]
pub struct Flags(pub(crate) u8);

impl Flags {
    pub const FIXED_FILE: Self = Self(1 << 0);
    pub const IO_DRAIN: Self = Self(1 << 1);
    pub const IO_LINK: Self = Self(1 << 2);
    pub const IO_HARDLINK: Self = Self(1 << 3);
    pub const ASYNC: Self = Self(1 << 4);
    pub const BUFFER_SELECT: Self = Self(1 << 5);

    /// No flags. Mirrors `bitflags`'s `empty()` method on the real
    /// crate's `Flags` type.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// Whether every flag in `other` is set.
    pub(crate) fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    /// Whether any flag the simulation rejects is set.
    pub(crate) fn has_unsupported(self) -> bool {
        const REJECTED: u8 =
            Flags::IO_DRAIN.0 | Flags::IO_LINK.0 | Flags::IO_HARDLINK.0 | Flags::BUFFER_SELECT.0;
        self.0 & REJECTED != 0
    }
}

impl std::ops::BitOr for Flags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for Flags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// What the SQE asks the simulation to do at completion time.
///
/// Stored on [`Entry`] in lieu of the kernel's opcode/field union.
/// The buffer pointers are unsafe by construction — same caller
/// invariants as the real crate (buffer must remain valid until the
/// CQE is reaped, no aliasing).
#[derive(Clone, Debug)]
pub(crate) enum OpKind {
    Transfer(Transfer),
    Fsync { fd: RawFd, data_only: bool },
    AsyncCancel { target_user_data: u64 },
}

impl OpKind {
    /// The descriptor the op works on, if it works on one.
    pub(crate) fn fd(&self) -> Option<RawFd> {
        match self {
            Self::Transfer(transfer) => Some(transfer.fd),
            Self::Fsync { fd, .. } => Some(*fd),
            Self::AsyncCancel { .. } => None,
        }
    }

    pub(crate) fn set_fd(&mut self, to: RawFd) {
        match self {
            Self::Transfer(transfer) => transfer.fd = to,
            Self::Fsync { fd, .. } => *fd = to,
            Self::AsyncCancel { .. } => {}
        }
    }
}

#[derive(Clone, Debug)]
pub(crate) struct Transfer {
    pub(crate) fd: RawFd,
    pub(crate) offset: u64,
    pub(crate) len: u32,
    pub(crate) buffer: Buffer,
}

impl Transfer {
    pub(crate) fn entry(fd: RawFd, offset: u64, len: u32, buffer: Buffer) -> Entry {
        let transfer = Self {
            fd,
            offset,
            len,
            buffer,
        };
        Entry::new(OpKind::Transfer(transfer))
    }
}

#[derive(Clone, Debug)]
pub(crate) enum Buffer {
    Read(*mut u8),
    Write(*const u8),
}

// The submitter keeps the buffer valid until completion, with exclusive
// access for reads. The host registry serializes completion on all threads.
unsafe impl Send for Buffer {}
unsafe impl Sync for Buffer {}

/// Submission queue handle. Borrows the ring for the duration of its
/// existence (or, for `submission_shared`, asserts unique writer
/// access, see [`crate::IoUring::submission_shared`]).
///
/// Like the real crate, the handle keeps its own view of the queue. Pushed
/// entries stay private to it until it publishes them, through
/// [`SubmissionQueue::sync`] or when it is dropped, and it learns how many
/// entries the ring has consumed only in `sync`. The handle is neither
/// `Send` nor `Sync`, as in the real crate, so staged entries never leave
/// the thread that pushed them.
#[cfg(feature = "fs")]
pub struct SubmissionQueue<'a> {
    ring: &'a RingId,
    /// Entries pushed through this handle that have not been published
    /// to the ring yet.
    staged: Vec<Entry>,
    /// Entries in the ring's queue as of the last `new` or `sync`.
    unconsumed: usize,
    capacity: usize,
    _not_send: std::marker::PhantomData<*mut ()>,
}

/// Returned when the SQ is full or its ring is unavailable on the entered host.
#[derive(Debug)]
pub struct PushError;

impl std::fmt::Display for PushError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("submission queue is full")
    }
}

impl std::error::Error for PushError {}

/// What became of the staged entries when a handle tried to publish them.
#[cfg(feature = "fs")]
enum Publish {
    Done,
    /// The ring is not reachable on the entered host. The entries stay staged.
    Unavailable,
    /// Publishing would put more entries in the ring than its depth. The
    /// entries are discarded so that dropping the handle does not report
    /// the same violation twice.
    Overflow {
        depth: usize,
        queued: usize,
    },
}

#[cfg(feature = "fs")]
impl<'a> SubmissionQueue<'a> {
    pub(crate) fn new(ring: &'a RingId) -> Self {
        let (unconsumed, capacity) = ring
            .with(|r, _| (r.sq.len(), r.depth as usize))
            .unwrap_or((0, 0));
        Self {
            ring,
            staged: Vec::new(),
            unconsumed,
            capacity,
            _not_send: std::marker::PhantomData,
        }
    }

    /// Push one SQE into the ring's submission queue.
    ///
    /// The entry stays private to this handle until [`Self::sync`] runs
    /// or the handle is dropped.
    ///
    /// # Safety
    ///
    /// Mirrors the real crate's contract: the caller must be the sole
    /// writer of the SQ. The simulation checks only that publishing does
    /// not take the queue past its depth. Nonempty buffers must remain
    /// valid until completion or cancellation, with exclusive access for a
    /// read into the buffer.
    pub unsafe fn push(&mut self, entry: &Entry) -> Result<(), PushError> {
        // A ring that is not on the entered host cannot take entries later.
        if self.is_full() || self.ring.with(|_, _| ()).is_err() {
            return Err(PushError);
        }
        self.staged.push(entry.clone());
        Ok(())
    }

    /// Number of entries currently queued (not yet submitted), including
    /// entries pushed through this handle that are not yet published.
    ///
    /// Entries the ring has submitted since the last [`Self::sync`] still
    /// count, as in the real crate.
    pub fn len(&self) -> usize {
        self.unconsumed + self.staged.len()
    }

    /// Whether the SQ has no queued entries.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Whether the SQ is at its configured depth.
    pub fn is_full(&self) -> bool {
        self.len() >= self.capacity
    }

    /// Maximum SQ depth.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Publish the entries pushed through this handle so the next
    /// `submit()` sees them, then refresh the count of entries the ring
    /// still holds. Mirrors the real crate, where this stores the userspace
    /// tail for the kernel to read and reloads the kernel head.
    ///
    /// # Panics
    ///
    /// Panics if there are staged entries and the ring's host is not
    /// entered, or if publishing would take the ring past its depth, which
    /// happens when more than one handle writes to the SQ.
    pub fn sync(&mut self) {
        match self.publish() {
            Publish::Done => {}
            Publish::Unavailable if self.staged.is_empty() => {}
            Publish::Unavailable => {
                panic!("SubmissionQueue::sync called with the ring's host not entered")
            }
            Publish::Overflow { depth, queued } => overflow(depth, queued),
        }
    }

    fn publish(&mut self) -> Publish {
        let staged = &mut self.staged;
        let published = self.ring.with(|ring, _| {
            let depth = ring.depth as usize;
            let queued = ring.sq.len() + staged.len();
            if queued > depth {
                return Err(Publish::Overflow { depth, queued });
            }
            ring.sq.extend(staged.drain(..));
            Ok(ring.sq.len())
        });
        match published {
            Ok(Ok(len)) => {
                self.unconsumed = len;
                Publish::Done
            }
            Ok(Err(refused)) => {
                self.staged.clear();
                refused
            }
            Err(_) => Publish::Unavailable,
        }
    }
}

#[cfg(feature = "fs")]
fn overflow(depth: usize, queued: usize) -> ! {
    panic!(
        "submission queue holds {queued} entries on a ring of depth {depth}; \
         only one handle may write to the SQ at a time"
    )
}

#[cfg(feature = "fs")]
impl Drop for SubmissionQueue<'_> {
    fn drop(&mut self) {
        // Staged entries cannot outlive a ring that is gone, so only the
        // depth bound is worth reporting here.
        if let Publish::Overflow { depth, queued } = self.publish() {
            if !std::thread::panicking() {
                overflow(depth, queued);
            }
        }
    }
}

mod private {
    pub trait Sealed {}
    impl Sealed for super::Entry {}
}

#[cfg(all(test, feature = "fs"))]
mod tests {
    use crate::host::{enter, EnterCtx, IoUringHostState};
    use crate::{opcode, types, IoUring};
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    fn fsync() -> super::Entry {
        opcode::Fsync::new(types::Fd(-1)).build()
    }

    #[test]
    fn sync_without_the_host_keeps_staged_entries() {
        let host = Arc::new(Mutex::new(IoUringHostState::new()));
        let ctx = || EnterCtx {
            now: Duration::ZERO,
        };
        let guard = enter(&host, ctx());
        let mut ring = IoUring::new(4).unwrap();
        let mut sq = ring.submission();
        unsafe { sq.push(&fsync()).unwrap() };
        drop(guard);

        let result = catch_unwind(AssertUnwindSafe(|| sq.sync()));
        assert!(result.is_err(), "sync must not drop entries silently");
        assert_eq!(sq.len(), 1);

        let _guard = enter(&host, ctx());
        sq.sync();
        let queued = host.lock().unwrap().rings.values().next().unwrap().sq.len();
        assert_eq!(queued, 1);
    }
}
