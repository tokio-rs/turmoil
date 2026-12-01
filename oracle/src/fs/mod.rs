//! The suite of the filesystem: `tokio::fs`, and the shim of it in
//! `turmoil`.
//!
//! A case names the functions and types through `fs`, which is the module
//! of its arm, and works below [`Transcript::root`](crate::Transcript::root):
//! a directory of its own, empty at the start.

use crate::observe::Numbers;
use crate::run::Suite;

/// The filesystem shim fails with the numbers of the system, so the
/// transcripts tell them.
pub(crate) const SUITE: Suite = Suite {
    files: true,
    netns: false,
    numbers: Numbers::All,
    crates: &["tokio"],
};

/// The real arm: `tokio::fs`, in a scratch directory of the machine. Its
/// runs take turns on two filesystems: that of `TMPDIR`, and that of the
/// build.
#[path = "."]
pub mod real {
    pub use crate::real_cases as cases;
    pub use crate::{settle, soon, Bytes, Dbg, Octal, Transcript};
    pub use std::fs as std_fs;
    pub use std::fs::{FileType, Metadata, Permissions};
    pub use tokio::fs;

    use crate::job::Job;
    use crate::Case;
    use std::sync::mpsc::{channel, Sender};
    use tokio::task::{spawn_blocking, JoinHandle};

    // Each arm compiles the same helpers against its own names.
    #[allow(clippy::duplicate_mod)]
    #[path = "prelude.rs"]
    mod prelude;
    pub use prelude::*;

    #[doc(hidden)]
    pub fn run<F: AsyncFnOnce(&mut Transcript)>(case: Case, f: F) {
        super::SUITE.real(case, f)
    }

    /// The one thread that Tokio works on files with, kept busy until it
    /// is released: what a case asks of Tokio meanwhile stays in flight.
    ///
    /// That takes a runtime with one such thread, which is not what the
    /// users of Tokio have. A case that holds it says so in `cases!`,
    /// with `#[one_thread]` before its name.
    pub struct Held {
        release: Sender<()>,
        thread: JoinHandle<bool>,
    }

    impl Held {
        pub fn thread() -> Self {
            let crowd = Job::current().is_some_and(|job| job.crowd());
            assert!(
                !crowd,
                "a case that holds the thread is marked #[one_thread] in cases!"
            );
            let (release, held) = channel();
            let thread = spawn_blocking(move || held.recv().is_ok());
            Self { release, thread }
        }

        pub async fn release(self) {
            self.release.send(()).unwrap();
            self.thread.await.unwrap();
        }
    }
}

/// The real arm of an area that the simulation has no arm for.
pub mod real_only {
    pub use super::real::*;
    pub use crate::real_only_cases as cases;
}

/// The simulated arm: `turmoil::fs::shim::tokio::fs`, on the filesystem
/// of a simulated host. Each case runs in two worlds: one where the disk
/// answers at once, as turmoil has it unless told otherwise, and one
/// where it takes its time.
#[path = "."]
pub mod sim {
    pub use crate::disk_sim_cases as cases;
    pub use crate::{settle, soon, Bytes, Dbg, Octal, Transcript};
    pub use turmoil::fs::shim::std::fs as std_fs;
    pub use turmoil::fs::shim::tokio::fs;
    pub use turmoil::fs::shim::tokio::fs::{FileType, Metadata, Permissions};

    use crate::job::Job;
    use crate::run::{guarded, simulated, Suite, SIM_LIMIT};
    use crate::{Case, World};
    use std::time::{Duration, UNIX_EPOCH};

    // Each arm compiles the same helpers against its own names.
    #[allow(clippy::duplicate_mod)]
    #[path = "prelude.rs"]
    mod prelude;
    pub use prelude::*;

    /// The scratch directory of a simulated host. A note is searched for
    /// this name, so it is one that no case writes by chance.
    const ROOT: &str = "/turmoil-oracle-scratch";

    /// How many seeds a case runs under. What the simulation draws from
    /// them has to make no difference to a case.
    const SEEDS: u64 = 3;

    #[doc(hidden)]
    pub fn run<F: AsyncFnOnce(&mut Transcript) + 'static>(case: Case, f: F) {
        client(super::SUITE, case, f)
    }

    /// Runs `f` as the one client of a simulation, if this process is a
    /// run. Otherwise, makes the runs.
    pub(crate) fn client<F>(suite: Suite, case: Case, f: F)
    where
        F: AsyncFnOnce(&mut Transcript) + 'static,
    {
        let Some(job) = Job::current() else {
            return simulated(case, SEEDS);
        };
        let mut builder = turmoil::Builder::new();
        // A time of day that is the same on every run, and a simulation
        // that gives up later than the case does.
        let epoch = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        builder.rng_seed(job.seed()).epoch(epoch);
        builder.simulation_duration(SIM_LIMIT * 2);
        if job.world() == World::Latency {
            builder.fs().io_latency();
        }
        let mut sim = builder.build();
        sim.client("oracle", async move {
            std_fs::create_dir(ROOT)?;
            let transcript = suite.transcript(job.simulated(), Some(ROOT.into()));
            guarded(SIM_LIMIT, transcript, f).await;
            Ok(())
        });
        sim.run().expect("a simulation that runs to its end");
    }

    /// What stands in for the thread that Tokio works on files with:
    /// nothing. A simulation has no such thread to hold, and what a case
    /// asks of it meanwhile is done as ever.
    pub struct Held;

    impl Held {
        pub fn thread() -> Self {
            Held
        }

        pub async fn release(self) {}
    }
}
