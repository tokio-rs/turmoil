//! What the cases of io_uring share. Each arm compiles this against its
//! own ring.

use super::io_uring::{cqueue, squeue, IoUring};
use super::AsyncFd;
use crate::Ret;
use std::os::fd::{AsRawFd, RawFd};
use tokio::io::Interest;

/// The descriptor of a ring, for an [`AsyncFd`] to wait on.
struct RingFd(RawFd);

impl AsRawFd for RingFd {
    fn as_raw_fd(&self) -> RawFd {
        self.0
    }
}

/// Waits for `count` completions and takes them off the ring, in the
/// order the ring has them.
pub async fn reap(ring: &mut IoUring, count: usize) -> Vec<cqueue::Entry> {
    // Tokio has a newer name for this, and the simulation only this one.
    #[allow(deprecated)]
    let ready = AsyncFd::with_interest(RingFd(ring.as_raw_fd()), Interest::READABLE).unwrap();
    let mut reaped = Vec::new();
    loop {
        let mut completions = ring.completion();
        completions.sync();
        reaped.extend(completions.by_ref().take(count - reaped.len()));
        if reaped.len() == count {
            return reaped;
        }
        ready.readable().await.unwrap().clear_ready();
    }
}

/// Submits `entries`, whose `user_data` counts up from one, and waits for
/// them all. Returns what each came to, in the order of `entries`: rings
/// complete in an order of their own.
///
/// The ring has the buffers of the entries until this returns. So a case
/// keeps them alive and in place, and runs this to its end: a future that
/// is dropped half way leaves the ring writing to them.
pub async fn results(ring: &mut IoUring, entries: &[squeue::Entry]) -> Vec<Ret> {
    for entry in entries {
        // SAFETY: the buffers outlast the completions, as said above.
        unsafe { ring.submission().push(entry).unwrap() };
    }
    ring.submit().unwrap();
    let mut results: Vec<_> = entries.iter().map(|_| None).collect();
    for completion in reap(ring, entries.len()).await {
        let entry = completion.user_data() as usize;
        let index = entry.checked_sub(1);
        let slot = index.and_then(|index| results.get_mut(index));
        let slot = slot.expect("an entry numbered from one, in the order of the entries");
        let twice = slot.replace(Ret(completion.result()));
        assert!(twice.is_none(), "two completions for entry {entry}");
    }
    let known = |result: Option<Ret>| result.expect("a result for each entry");
    results.into_iter().map(known).collect()
}
