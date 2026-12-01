//! Running a case, in a way that both arms share.

use crate::case::{Case, World};
use crate::job::{Job, Outcome, Setup, Sink};
use crate::judge::{self, Gaps};
use crate::observe::{Numbers, Redaction};
use crate::transcript::Transcript;
use std::any::Any;
use std::ffi::CString;
use std::fs::Permissions;
use std::future::Future;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Command;
use std::sync::{Arc, Barrier};
use std::task::{Context, Poll};
use std::time::Duration;
use std::{env, fs, io, mem, time};
use tempfile::TempDir;
use tokio::runtime::Builder;
use tokio::task::{spawn_blocking, LocalSet};
use tokio::time::{timeout, Instant};

/// How long a case may take on the real system, by the clock of the
/// machine, and how long its process is waited for.
const REAL_LIMIT: Duration = Duration::from_secs(20);
const REAL_PATIENCE: Duration = Duration::from_secs(40);

/// How long a case may take in a simulation, by the clock of that, and
/// how long its process is waited for, by the clock of the machine.
pub(crate) const SIM_LIMIT: Duration = Duration::from_secs(20);
const SIM_PATIENCE: Duration = Duration::from_secs(10);

/// How many times in a row a case may be polled without time passing. A
/// simulation moves nothing until its time passes, so a case that waits
/// by yielding is polled forever there.
const SPINS: u32 = 100_000;

/// How many threads a crowd starts with. Tokio starts a thread when it
/// has work and none to spare, so that the first of several things asked
/// at once would get a head start.
const CROWD: usize = 8;

/// What a panic had to say.
fn message(panic: Box<dyn Any + Send>) -> String {
    let text = panic.downcast_ref::<&str>().map(|text| (*text).to_owned());
    let text = text.or_else(|| panic.downcast_ref::<String>().cloned());
    text.unwrap_or_else(|| "with no message".to_owned())
}

/// Why a case stopped before its end.
enum Stop {
    Panicked(String),
    Livelocked,
}

/// A case, kept from taking its run down with it: it ends where it
/// panics, and where it spins.
struct Contained<F> {
    case: Pin<Box<F>>,
    /// When the case was last polled, and how many times in a row then.
    polled: (Option<Instant>, u32),
}

impl<F: Future> Future for Contained<F> {
    type Output = Result<F::Output, Stop>;

    fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let now = Some(Instant::now());
        let spins = match self.polled {
            (at, spins) if at == now => spins + 1,
            _ => 0,
        };
        self.polled = (now, spins);
        if spins > SPINS {
            return Poll::Ready(Err(Stop::Livelocked));
        }
        let polled = catch_unwind(AssertUnwindSafe(|| self.case.as_mut().poll(cx)));
        match polled {
            Ok(Poll::Ready(output)) => Poll::Ready(Ok(output)),
            Ok(Poll::Pending) => Poll::Pending,
            Err(panic) => Poll::Ready(Err(Stop::Panicked(message(panic)))),
        }
    }
}

/// Runs `case` to its end, or to where it stops short, and has the
/// transcript say which.
pub(crate) async fn guarded<F>(limit: Duration, mut transcript: Transcript, case: F)
where
    F: AsyncFnOnce(&mut Transcript),
{
    transcript.sink().started();
    let polled = (None, 0);
    let case = Box::pin(case(&mut transcript));
    let ended = timeout(limit, Contained { case, polled }).await;
    let sink = transcript.sink();
    match ended {
        Ok(Ok(())) => sink.done(),
        Ok(Err(Stop::Livelocked)) => sink.livelocked(),
        Ok(Err(Stop::Panicked(message))) => {
            eprintln!("the case panicked: {message}");
            sink.panicked()
        }
        Err(_) => sink.timed_out(),
    }
}

/// What the cases of a suite work with, whichever arm they run in.
#[derive(Clone, Copy)]
pub(crate) struct Suite {
    /// Whether a case gets a scratch directory.
    pub(crate) files: bool,
    /// Whether the real arm gets a network of its own.
    pub(crate) netns: bool,
    /// Which errors the transcripts tell the number of.
    pub(crate) numbers: Numbers,
    /// The crates that the real arm is: what they do is the oracle.
    pub(crate) crates: &'static [&'static str],
}

impl Suite {
    /// The transcript of a run of this suite, which goes into `sink`. The
    /// files of the run go below `root`.
    pub(crate) fn transcript(self, sink: Sink, root: Option<PathBuf>) -> Transcript {
        Transcript::new(sink, Redaction::new(root, self.numbers))
    }

    /// The test of a case in the real arm. It runs the case several times,
    /// each in a process of its own, to verify the snapshot or to record
    /// it. In such a process, it is the run.
    pub(crate) fn real<F>(self, case: Case, f: F)
    where
        F: AsyncFnOnce(&mut Transcript),
    {
        let Some(job) = Job::current() else {
            if judge::recording() {
                self.fit(case);
            }
            let run = |index| self.observed(case, index);
            return judge::oracle(case, self.origin(), run);
        };
        let (sink, root) = job.real();
        let mut builder = Builder::new_current_thread();
        builder.enable_all();
        if !job.crowd() {
            // Tokio hands the work on a file to the threads it has for
            // what blocks. With one of them it is done in order.
            builder.max_blocking_threads(1);
        }
        let runtime = builder.build().unwrap();
        let transcript = self.transcript(sink, root);
        let run = async {
            if job.crowd() {
                crowd().await;
            }
            guarded(REAL_LIMIT, transcript, f).await
        };
        LocalSet::new().block_on(&runtime, run);
    }

    /// Makes run `index` of the real arm. The runs differ in what should
    /// make no difference to a case: the filesystem its files are on,
    /// whether its threads share a CPU, and whether Tokio has one thread
    /// for what blocks or many. The first two runs are as plain as runs
    /// get, and they are the ones that verify a snapshot.
    fn observed(self, case: Case, index: usize) -> Outcome {
        let bases = bases(case);
        let base = &bases[index % bases.len()];
        let made = || TempDir::new_in(base).expect("a scratch directory");
        let scratch = self.files.then(made);
        let setup = Setup {
            root: scratch.as_ref().map(|scratch| scratch.path().to_owned()),
            pinned: index / bases.len() % 2 == 1,
            crowd: self.files && !case.one_thread && index >= bases.len(),
            netns: self.netns,
            ..Setup::simulated(World::Usual, 0)
        };
        let deadline = time::Instant::now() + REAL_PATIENCE;
        let outcome = setup.start(case).finish(deadline);
        if let Some(scratch) = scratch {
            // The one to remove it is the user whom the case may have
            // denied it.
            unlock(scratch.path());
            let removed = scratch.close();
            removed.unwrap_or_else(|error| panic!("{case}: its scratch directory stays: {error}"));
        }
        outcome
    }

    /// Refuses to record where a snapshot would not be what it says: a
    /// case with files is recorded on two kinds of filesystem.
    fn fit(self, case: Case) {
        let [tmp, build] = bases(case);
        let one = self.files && filesystem(&tmp).f_type == filesystem(&build).f_type;
        let (tmp, build) = (tmp.display(), build.display());
        let unfit = format!("{tmp} and {build} are on one kind of filesystem");
        let other = "set TMPDIR to a directory on another, like /dev/shm";
        assert!(!one, "{case}: nothing is recorded here: {unfit}: {other}");
    }

    /// Where the real arm runs: the system, the compiler, and the versions
    /// of the crates that are the oracle.
    fn origin(self) -> String {
        let release = fs::read_to_string("/proc/sys/kernel/osrelease").unwrap_or_default();
        let compiler = Command::new("rustc").arg("--version").output().ok();
        let compiler = compiler.map(|told| String::from_utf8_lossy(&told.stdout).into_owned());
        let compiler = compiler.as_deref().and_then(|told| told.split(" (").next());
        let lock = Path::new(env!("CARGO_MANIFEST_DIR")).join("../Cargo.lock");
        let lock = fs::read_to_string(lock).unwrap_or_default();
        let version = |name: &&str| {
            let package = format!("name = \"{name}\"\nversion = \"");
            let after = lock.split_once(&package).map(|(_, after)| after);
            let version = after.and_then(|after| after.split('"').next());
            format!("{name} {}", version.unwrap_or("of some version"))
        };
        let crates: Vec<_> = self.crates.iter().map(version).collect();
        let (release, compiler) = (release.trim(), compiler.unwrap_or("rustc").trim());
        format!("Linux {release}, {compiler}, {}", crates.join(", "))
    }
}

/// The directories that the scratch directories of a real run take turns
/// in: that of `TMPDIR`, and one of the build.
fn bases(case: Case) -> [PathBuf; 2] {
    [env::temp_dir(), PathBuf::from(case.scratch)]
}

/// What the system tells of the filesystem that `path` is on: its kind,
/// for one.
fn filesystem(path: &Path) -> libc::statfs {
    let path = CString::new(path.as_os_str().as_bytes()).expect("a path without a NUL");
    // SAFETY: the path ends in a NUL, and the answer is plain data that
    // the call fills in.
    unsafe {
        let mut told: libc::statfs = mem::zeroed();
        let asked = libc::statfs(path.as_ptr(), &mut told);
        assert_eq!(asked, 0, "statfs: {}", io::Error::last_os_error());
        told
    }
}

/// Gives the owner every permission on the directories at and below
/// `root`, so that it can be removed whatever a case left closed in it. A
/// link is not followed: it may lead out of the scratch directory.
fn unlock(root: &Path) {
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        if !fs::symlink_metadata(&dir).is_ok_and(|meta| meta.is_dir()) {
            continue;
        }
        // What cannot be opened up is left for the removal to complain of.
        let _ = fs::set_permissions(&dir, Permissions::from_mode(0o700));
        let entries = fs::read_dir(&dir).into_iter().flatten().flatten();
        pending.extend(entries.map(|entry| entry.path()));
    }
}

/// Starts the threads of a crowd, and has them all at rest: what a case
/// then asks of Tokio at once starts level, on a thread each.
async fn crowd() {
    let level = Arc::new(Barrier::new(CROWD));
    let wait = |_| {
        let level = level.clone();
        spawn_blocking(move || {
            level.wait();
        })
    };
    let waiting: Vec<_> = (0..CROWD).map(wait).collect();
    for thread in waiting {
        thread.await.expect("a thread that waits");
    }
}

/// The test of a case in a simulated arm, when it is not itself a run:
/// it makes `seeds` runs, each in a process of its own, and holds what
/// they did to the snapshot.
pub(crate) fn simulated(case: Case, seeds: u64) {
    let gaps = Gaps::asked();
    let runs = |world| {
        let running = (0..seeds).map(|seed| Setup::simulated(world, seed).start(case));
        let running: Vec<_> = running.collect();
        let deadline = time::Instant::now() + SIM_PATIENCE;
        let finished = running.into_iter().map(|run| run.finish(deadline));
        finished.collect::<Vec<_>>()
    };
    // To put a gap of a world of its own on file, it takes knowing what
    // the usual world does.
    let apart = case.world != World::Usual && gaps == Gaps::Accept;
    let usual = apart.then(|| runs(World::Usual));
    judge::subject(case, gaps, runs(case.world), usual)
}
