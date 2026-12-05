//! Type fragments mirroring [`io_uring::types`](https://docs.rs/io-uring/0.7/io_uring/types).

use std::os::fd::RawFd;
use std::time::Duration;

/// File-descriptor wrapper consumed by opcode builders.
///
/// Holds the same kind of integer the real crate accepts. In the
/// simulation the integer is one allocated by
/// [`turmoil_fs::FsState::alloc_fd`] (file fds) or
/// [`crate::host::IoUringHostState::alloc_ring_fd`] (ring fds),
/// each from a distinct subrange above `SIM_FD_BASE`. Resolved back to
/// per-host state at completion time.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub struct Fd(pub RawFd);

/// Index into the table of files registered with
/// [`crate::Submitter::register_files`], mirroring
/// [`io_uring::types::Fixed`](https://docs.rs/io-uring/0.7/io_uring/types/struct.Fixed.html).
///
/// An opcode built with a `Fixed` target names a registered slot instead of
/// a descriptor. The slot is looked up when the ring accepts the entry, and
/// an index with no file behind it completes with `-EBADF`.
#[derive(Copy, Clone, Eq, PartialEq, Debug)]
pub struct Fixed(pub u32);

/// The two ways an opcode names the file it works on.
pub(crate) mod sealed {
    use super::{Fd, Fixed};
    use std::os::fd::RawFd;

    #[derive(Copy, Clone, Eq, PartialEq, Debug)]
    pub enum Target {
        Fd(RawFd),
        Fixed(u32),
    }

    /// Implemented by [`Fd`] and [`Fixed`], as in the real crate. Opcodes
    /// that work on a file take either.
    pub trait UseFixed: Sized {
        fn into(self) -> Target;
    }

    impl UseFixed for Fd {
        fn into(self) -> Target {
            Target::Fd(self.0)
        }
    }

    impl UseFixed for Fixed {
        fn into(self) -> Target {
            Target::Fixed(self.0)
        }
    }
}

/// Options for [`crate::opcode::Fsync`], mirroring
/// [`io_uring::types::FsyncFlags`](https://docs.rs/io-uring/0.7/io_uring/types/struct.FsyncFlags.html).
#[derive(Copy, Clone, Default, Eq, PartialEq, Debug)]
pub struct FsyncFlags(u32);

impl FsyncFlags {
    /// `IORING_FSYNC_DATASYNC`: sync the data of the file and only the
    /// attributes needed to read it back, as `fdatasync(2)` does.
    pub const DATASYNC: Self = Self(1 << 0);

    /// No flags: a full `fsync(2)`.
    pub const fn empty() -> Self {
        Self(0)
    }

    /// The raw bits.
    pub const fn bits(&self) -> u32 {
        self.0
    }

    /// Whether every flag in `other` is set.
    pub const fn contains(&self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }
}

impl std::ops::BitOr for FsyncFlags {
    type Output = Self;
    fn bitor(self, rhs: Self) -> Self {
        Self(self.0 | rhs.0)
    }
}

impl std::ops::BitOrAssign for FsyncFlags {
    fn bitor_assign(&mut self, rhs: Self) {
        self.0 |= rhs.0;
    }
}

/// Mirrors [`io_uring::types::Timespec`].
#[derive(Copy, Clone, Default, Debug, PartialEq, Eq)]
pub struct Timespec {
    pub(crate) sec: u64,
    pub(crate) nsec: u32,
}

impl Timespec {
    /// Construct a zero-duration `Timespec`. Use [`Timespec::sec`]
    /// and [`Timespec::nsec`] to set the components.
    pub const fn new() -> Self {
        Self { sec: 0, nsec: 0 }
    }

    /// Replace the second component.
    pub const fn sec(mut self, sec: u64) -> Self {
        self.sec = sec;
        self
    }

    /// Replace the nanosecond component.
    pub const fn nsec(mut self, nsec: u32) -> Self {
        self.nsec = nsec;
        self
    }
}

impl From<Duration> for Timespec {
    fn from(d: Duration) -> Self {
        Self {
            sec: d.as_secs(),
            nsec: d.subsec_nanos(),
        }
    }
}

/// Arguments for [`crate::Submitter::submit_with_args`].
///
/// The timespec timeout is validated for shape (nsec must be a valid
/// nanosecond) but is not used to bound a wait — `submit_with_args`
/// is sync and the simulation cannot block sync code on simulated
/// time. Tests needing a real wall-time bound should await on
/// [`crate::AsyncFd::readable`] inside a
/// `tokio::time::timeout`. The sigmask field exists for source
/// compatibility but is ignored.
#[derive(Default)]
pub struct SubmitArgs<'a> {
    pub(crate) timeout: Option<Timespec>,
    _lifetime: std::marker::PhantomData<&'a ()>,
}

impl<'a> SubmitArgs<'a> {
    /// Construct empty args.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a timeout for [`crate::Submitter::submit_with_args`].
    pub fn timespec(mut self, ts: &'a Timespec) -> Self {
        self.timeout = Some(*ts);
        self
    }
}
