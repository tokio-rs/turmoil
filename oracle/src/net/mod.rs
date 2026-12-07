//! The suite of the network: `tokio::net`, and the shim of it in
//! `turmoil_net`.
//!
//! A case names the types through `net`, which is the module of its arm.
//! Both arms have one host with nothing but a loopback, and no port of it
//! in use: the real arm runs in a network namespace of its own, as a user
//! with no privilege over it.
//!
//! `turmoil_net` promises the kind of an error, and makes most of its
//! errors from one. So the transcripts tell the number of an error only
//! where the kind says nothing.

use crate::observe::Numbers;
use crate::run::Suite;

const SUITE: Suite = Suite {
    files: false,
    netns: true,
    numbers: Numbers::Uncategorized,
    crates: &["tokio"],
};

/// The real arm: `tokio::net`, on the loopback of a network namespace.
#[path = "."]
pub mod real {
    pub use crate::real_cases as cases;
    pub use crate::{settle, soon, Bytes, Dbg, Octal, Port, Transcript};
    pub use tokio::net;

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
pub mod real_only {
    pub use super::real::*;
    pub use crate::real_only_cases as cases;
}

/// The simulated arm: `turmoil_net::shim::tokio::net`, on the loopback of
/// a simulated host.
#[path = "."]
pub mod sim {
    pub use crate::sim_cases as cases;
    pub use crate::{settle, soon, Bytes, Dbg, Octal, Port, Transcript};
    pub use turmoil_net::shim::tokio::net;

    use super::SUITE;
    use crate::job::Job;
    use crate::run::{guarded, simulated, SIM_LIMIT};
    use crate::Case;
    use turmoil_net::fixture::lo;

    // Each arm compiles the same helpers against its own names.
    #[allow(clippy::duplicate_mod)]
    #[path = "prelude.rs"]
    mod prelude;
    pub use prelude::*;

    #[doc(hidden)]
    pub fn run<F: AsyncFnOnce(&mut Transcript) + 'static>(case: Case, f: F) {
        // The simulation takes no seed: two runs tell if it wavers.
        let Some(job) = Job::current() else {
            return simulated(case, 2);
        };
        let transcript = SUITE.transcript(job.simulated(), None);
        lo(guarded(SIM_LIMIT, transcript, f))
    }
}
