//! Waiting, in a way that means the same on the clock of a machine and on
//! the clock of a simulation.
//!
//! A case that waits a time it made up has two ways to be wrong: too
//! short for a busy machine, or just long enough for a simulation that
//! compresses time. These are the two waits there are.
//!
//! Neither returns in a simulation while a `spawn_blocking` task of the
//! case is running: the clock of a simulation stands still until it ends.

use std::future::Future;
use std::task::Poll;
use std::time::Duration;
use tokio::time::{sleep, timeout};

/// Long enough for what is on its way to have arrived, and for a clock
/// that stamps files to have moved on.
const SETTLE: Duration = Duration::from_millis(25);

/// How long to wait for what should not happen.
const PATIENCE: Duration = Duration::from_millis(250);

/// Lets what is under way come to rest: bytes that were sent arrive, a
/// connection that was closed is seen to be, and a timestamp taken after
/// is later than one taken before.
///
/// Yielding is no substitute. The real system needs no more than that,
/// but a simulation moves nothing until its time passes.
pub async fn settle() {
    sleep(SETTLE).await
}

/// Waits a while for `future`: `Ready` with what it came to, or `Pending`
/// if it is still waiting then. This is how a case notes that something
/// does not happen.
pub async fn soon<F: Future>(future: F) -> Poll<F::Output> {
    let waited = timeout(PATIENCE, future).await;
    waited.map_or(Poll::Pending, Poll::Ready)
}
