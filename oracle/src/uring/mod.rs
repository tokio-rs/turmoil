//! The suite of io_uring: the `io-uring` crate on a ring of the kernel,
//! and the shim of it in `turmoil`.
//!
//! A case names the ring through `io_uring`, its files through `std_fs`
//! and the readiness of the ring through `AsyncFd`, each of which is that
//! of its arm. Files live below
//! [`Transcript::root`](crate::Transcript::root).

use crate::observe::Numbers;
use crate::run::Suite;

/// A completion carries the number of an error, so the transcripts tell
/// the numbers.
const SUITE: Suite = Suite {
    crates: &["tokio", "io-uring"],
    numbers: Numbers::All,
    ..crate::fs::SUITE
};

/// The real arm: a ring of the kernel, and files in a scratch directory
/// of the machine.
#[cfg(target_os = "linux")]
#[path = "."]
pub mod real {
    pub use crate::real_cases as cases;
    pub use crate::{settle, soon, Bytes, Dbg, Octal, Ret, Transcript};
    pub use ::io_uring;
    pub use std::fs as std_fs;
    pub use tokio::io::unix::AsyncFd;

    use crate::Case;

    // Each arm compiles the same helpers against its own names.
    #[allow(clippy::duplicate_mod)]
    #[path = "prelude.rs"]
    mod prelude;
    pub use prelude::*;

    #[doc(hidden)]
    pub fn run<F: AsyncFnOnce(&mut Transcript)>(case: Case, f: F) {
        super::SUITE.real(case, f)
    }
}

/// The real arm of an area that the simulation has no arm for.
#[cfg(target_os = "linux")]
pub mod real_only {
    pub use super::real::*;
    pub use crate::real_only_cases as cases;
}

/// The simulated arm: `turmoil::io_uring`, and files on the filesystem of
/// a simulated host, in the two worlds of the filesystem suite.
#[path = "."]
pub mod sim {
    pub use crate::disk_sim_cases as cases;
    pub use crate::{settle, soon, Bytes, Dbg, Octal, Ret, Transcript};
    pub use turmoil::fs::shim::std::fs as std_fs;
    pub use turmoil::io_uring;
    pub use turmoil::io_uring::AsyncFd;

    use crate::Case;

    // Each arm compiles the same helpers against its own names.
    #[allow(clippy::duplicate_mod)]
    #[path = "prelude.rs"]
    mod prelude;
    pub use prelude::*;

    #[doc(hidden)]
    pub fn run<F: AsyncFnOnce(&mut Transcript) + 'static>(case: Case, f: F) {
        crate::fs::sim::client(super::SUITE, case, f)
    }
}
