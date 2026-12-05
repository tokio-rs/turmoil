//! Submitter handle mirroring [`io_uring::Submitter`](https://docs.rs/io-uring/0.7/io_uring/struct.Submitter.html).

use super::host::RingId;
use super::sim::{PendingApply, RingState, EBADF, EINVAL};
use super::squeue::OpKind;
use super::types::SubmitArgs;
use std::io;
use std::os::fd::RawFd;
use std::time::Duration;
use turmoil_fs::FsState;

/// Handle for the submit side of the ring.
///
/// In the simulation, `submit()` walks the SQ, schedules a per-op
/// completion timestamp drawn from the configured I/O latency
/// distribution, and returns. CQEs become observable via the
/// [`crate::cqueue::CompletionQueue`] iterator as simulated
/// time advances past each timestamp.
pub struct Submitter<'a> {
    ring: &'a RingId,
}

impl<'a> Submitter<'a> {
    pub(crate) fn new(ring: &'a RingId) -> Self {
        Self { ring }
    }

    /// Push every published SQE into the in-flight set.
    ///
    /// Entries a [`crate::squeue::SubmissionQueue`] has pushed but not yet
    /// published, through `sync()` or by being dropped, are not submitted.
    ///
    /// Returns the number of SQEs accepted (matching the real kernel,
    /// which may submit fewer than queued). The simulation always
    /// accepts every published entry.
    pub fn submit(&self) -> io::Result<usize> {
        self.ring.with_fs(schedule_pending)
    }

    /// `submit()`, then in the real kernel block the calling thread
    /// until at least `want` CQEs are ready.
    ///
    /// In the simulation the call is sync and returns as soon as the
    /// SQ has been scheduled — there is no thread to block, and the
    /// turmoil runtime advances simulated time only on `await`
    /// points. Callers awaiting CQEs should use
    /// [`crate::AsyncFd::readable`] (which honors simulated
    /// time) instead. The `want` argument is accepted for API
    /// compatibility but has no in-sim effect.
    pub fn submit_and_wait(&self, want: usize) -> io::Result<usize> {
        self.submit_with_args(want, &SubmitArgs::default())
    }

    /// Submit + bounded wait, mirroring the real
    /// `Submitter::submit_with_args`. `args.timeout` is recorded but
    /// not honored: the simulation cannot block sync code on
    /// simulated time. If a test needs a timeout, await
    /// [`crate::AsyncFd::readable`] inside a
    /// `tokio::time::timeout` — both fire under simulated time and
    /// give the same observable behavior as the real kernel call.
    pub fn submit_with_args(&self, _want: usize, args: &SubmitArgs<'_>) -> io::Result<usize> {
        // Validate the timespec shape: tv_nsec must be < 1_000_000_000
        // per real-kernel rules. Surfaces an EINVAL on the call
        // itself, before any SQE is scheduled.
        if let Some(ts) = args.timeout {
            if ts.nsec >= 1_000_000_000 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "SubmitArgs::timespec: nsec must be < 1_000_000_000",
                ));
            }
        }
        self.submit()
    }
}

impl Submitter<'_> {
    /// Registers a table of files for use with [`crate::types::Fixed`].
    ///
    /// A descriptor of -1 leaves its slot empty, to fill in later with
    /// [`Submitter::register_files_update`]. Fails with `EBUSY` when a table
    /// is already registered, `EINVAL` for an empty list and `EBADF` for a
    /// descriptor that is not open.
    ///
    /// # Divergence from real Linux
    ///
    /// The kernel keeps a reference to a registered file, so an op still
    /// works after the descriptor is closed. The simulation looks the
    /// descriptor up when the op completes, as it does for any other op, so
    /// an op on a closed file completes with `-EBADF`.
    pub fn register_files(&self, fds: &[RawFd]) -> io::Result<()> {
        self.ring.with_fs(|fs, ring, _| {
            let files = fds
                .iter()
                .map(|&fd| slot(fs, fd))
                .collect::<io::Result<Vec<_>>>()?;
            ring.register_files(files)
        })?
    }

    /// Registers a table of `nr` empty slots.
    pub fn register_files_sparse(&self, nr: u32) -> io::Result<()> {
        self.ring
            .with(|ring, _| ring.register_files(vec![None; nr as usize]))?
    }

    /// Replaces the files in the table from slot `offset` on, with -1 to
    /// empty a slot. Returns how many slots were updated. Fails with `ENXIO`
    /// when no table is registered and `EINVAL` when the update runs past
    /// its end.
    pub fn register_files_update(&self, offset: u32, fds: &[RawFd]) -> io::Result<usize> {
        let files = fds
            .iter()
            .map(|&fd| (fd != -1).then_some(fd))
            .collect::<Vec<_>>();
        self.ring.with_fs(|fs, ring, _| {
            ring.update_files(offset, &files, |fd| fs.open_file(fd).is_some())
        })?
    }

    /// Drops the table of registered files. Fails with `ENXIO` when there
    /// is none.
    pub fn unregister_files(&self) -> io::Result<()> {
        self.ring.with(|ring, _| ring.unregister_files())?
    }
}

/// A slot of the table for the descriptor `fd`, empty for -1.
fn slot(fs: &FsState, fd: RawFd) -> io::Result<Option<RawFd>> {
    match fd {
        -1 => Ok(None),
        fd if fs.open_file(fd).is_some() => Ok(Some(fd)),
        _ => Err(io::Error::from_raw_os_error(EBADF)),
    }
}

/// Walk the ring's SQ; for each entry, sample latency and either
/// schedule a future CQE or post an immediate `EINVAL` CQE for
/// unsupported ops.
fn schedule_pending(fs: &mut FsState, ring: &mut RingState, now: Duration) -> usize {
    let accepted = ring.sq.len();
    while let Some(entry) = ring.sq.pop_front() {
        if entry.flags.has_unsupported() {
            ring.post_immediate_error(entry.user_data, -EINVAL, now);
            continue;
        }
        let fixed = entry.uses_fixed_file();
        let mut op = entry.op;
        if let (true, Some(slot)) = (fixed, op.fd()) {
            // The kernel looks the slot up when it takes the entry in.
            let Some(fd) = ring.registered(slot) else {
                ring.post_immediate_error(entry.user_data, -EBADF, now);
                continue;
            };
            op.set_fd(fd);
        }
        match op {
            OpKind::Transfer(io) => {
                let io = io.issue(fs);
                let when = now + io.latency(fs);
                ring.schedule(entry.user_data, when, PendingApply::Transfer(io));
            }
            OpKind::Fsync { fd, data_only } => {
                let latency = fs.calculate_latency(false);
                ring.schedule(
                    entry.user_data,
                    now + latency,
                    PendingApply::Fsync { fd, data_only },
                );
            }
            OpKind::AsyncCancel { target_user_data } => {
                ring.cancel(entry.user_data, target_user_data, now);
            }
        }
    }
    accepted
}
