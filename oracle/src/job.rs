//! A run of a case, in a process of its own.
//!
//! The test of a case never runs the case itself: it starts its own test
//! binary again, for that one test, and that process makes the run. So a
//! run that aborts, or that never comes back, ends a process the suite can
//! do without, and its transcript says how far it got. A process is also
//! what a real run needs for a network and a working directory of its own.

use crate::case::{Case, World};
use crate::confine::{confine, coreless};
use std::fs::{self, set_permissions, File, OpenOptions, Permissions};
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use std::{env, thread};
use tempfile::TempDir;

/// The variable that tells a process which run to make.
const JOB: &str = "TURMOIL_ORACLE_JOB";

/// How a run is set up.
pub(crate) struct Setup {
    /// The scratch directory of a real run of a suite with files.
    pub(crate) root: Option<PathBuf>,
    /// The world and the seed of a simulation.
    pub(crate) world: World,
    pub(crate) seed: u64,
    /// Whether the run keeps to one CPU, which runs its threads in turns.
    pub(crate) pinned: bool,
    /// Whether Tokio gets the threads of a runtime as its users build it
    /// for what blocks, and not just the one.
    pub(crate) crowd: bool,
    /// Whether the run gets a network of its own: a loopback, with the
    /// settings that Linux starts with.
    pub(crate) netns: bool,
}

impl Setup {
    /// A run of a simulation.
    pub(crate) fn simulated(world: World, seed: u64) -> Self {
        let (root, pinned, crowd, netns) = (None, false, false, false);
        Self {
            root,
            world,
            seed,
            pinned,
            crowd,
            netns,
        }
    }
}

/// How a run ended.
pub(crate) enum End {
    Completed,
    /// The run stopped short, and this is the word for how.
    Stopped(&'static str),
}

/// What a run left behind.
pub(crate) struct Outcome {
    /// What the case noted.
    pub(crate) lines: Vec<String>,
    pub(crate) end: End,
    /// What the run said on the way, to show when the outcome is not the
    /// one wanted.
    pub(crate) log: String,
}

impl Outcome {
    /// The transcript of the run. A run that stopped short says so in its
    /// last line, which no snapshot has.
    pub(crate) fn transcript(&self) -> String {
        let stopped = match self.end {
            End::Completed => None,
            End::Stopped(how) => Some(format!("!! {how}")),
        };
        let lines = self.lines.iter().chain(&stopped);
        lines.flat_map(|line| [line.as_str(), "\n"]).collect()
    }
}

/// The lines by which a run tells how it went, in the file of its
/// transcript. None of them is a note: no label starts like these.
const STARTED: &str = "== started";
const DONE: &str = "== done";
const PANICKED: &str = "!! panicked";
const TIMED_OUT: &str = "!! timed out";
const LIVELOCKED: &str = "!! livelocked";

/// A run that is under way in another process.
pub(crate) struct Running {
    case: Case,
    child: Child,
    dir: TempDir,
}

impl Setup {
    /// Starts the run in a process of its own.
    pub(crate) fn start(&self, case: Case) -> Running {
        let dir = TempDir::new().expect("a directory for the run");
        let said = File::create(dir.path().join("stderr")).expect("a file of the run");
        let exe = env::current_exe().expect("the test binary");
        let mut command = match self.netns {
            false => Command::new(&exe),
            true => {
                let mut unshare = Command::new("unshare");
                let own = ["--user", "--map-root-user", "--net", "--"];
                unshare.args(own).arg(&exe);
                unshare
            }
        };
        command.args(["--exact", case.test(), "--include-ignored", "--nocapture"]);
        command.env(JOB, self.told(&dir.path().join("transcript")));
        command.stdin(Stdio::null()).stdout(Stdio::null());
        command.stderr(said);
        let started = command.spawn();
        let child = started.unwrap_or_else(|error| panic!("{case}: {command:?}: {error}"));
        Running { case, child, dir }
    }

    /// The setup as the variable carries it: a line for each thing set.
    fn told(&self, transcript: &Path) -> String {
        let mut told = format!("transcript={}\nseed={}\n", transcript.display(), self.seed);
        let (pinned, crowd) = (("pinned", self.pinned), ("crowd", self.crowd));
        let flags = [pinned, crowd, ("netns", self.netns)];
        let set = flags.iter().filter(|(_, set)| *set);
        told.extend(set.map(|(flag, _)| format!("{flag}=\n")));
        let world = self.world.name();
        told.extend(world.map(|world| format!("world={world}\n")));
        let root = self.root.iter();
        told.extend(root.map(|root| format!("root={}\n", root.display())));
        told
    }
}

impl Running {
    /// Waits for the run, until `deadline` at the latest: a run that takes
    /// longer has hung, and is ended.
    pub(crate) fn finish(mut self, deadline: Instant) -> Outcome {
        let status = loop {
            match self.child.try_wait().expect("a process to wait for") {
                Some(status) => break Some(status),
                None if Instant::now() < deadline => thread::sleep(Duration::from_millis(2)),
                None => {
                    // It may have ended by now, which is as well.
                    let _ = self.child.kill();
                    let _ = self.child.wait();
                    break None;
                }
            }
        };
        let read = |name: &str| fs::read_to_string(self.dir.path().join(name)).unwrap_or_default();
        let (transcript, log) = (read("transcript"), said(&read("stderr")));
        let mut lines: Vec<_> = transcript.lines().map(str::to_owned).collect();
        let case = self.case;
        let started = !lines.is_empty() && lines.remove(0) == STARTED;
        assert!(started, "{case}: the run did not get to the case:\n{log}");
        let told = lines.pop_if(|line| line.starts_with(['=', '!']));
        let end = match (status, told.as_deref()) {
            (None, _) => End::Stopped("hung"),
            (Some(status), _) if status.signal().is_some() => End::Stopped("aborted"),
            (Some(status), _) if !status.success() => End::Stopped("crashed"),
            (Some(_), Some(DONE)) => End::Completed,
            (Some(_), Some(PANICKED)) => End::Stopped("panicked"),
            (Some(_), Some(TIMED_OUT)) => End::Stopped("timed out"),
            (Some(_), Some(LIVELOCKED)) => End::Stopped("livelocked"),
            (Some(_), told) => panic!("{case}: the run ended with {told:?}:\n{log}"),
        };
        Outcome { lines, end, log }
    }
}

/// What a run said that is worth showing: not the frames of a backtrace,
/// and not more than a screen of the rest.
fn said(stderr: &str) -> String {
    let number = |text: &str| text.parse::<u32>().is_ok();
    let numbered = |line: &str| line.split_once(": ").is_some_and(|(n, _)| number(n));
    let frame = |line: &str| line.starts_with("at ") || numbered(line);
    let shown = |line: &&str| !line.is_empty() && !frame(line.trim_start());
    let lines = stderr.lines().filter(shown);
    lines.take(40).flat_map(|line| [line, "\n"]).collect()
}

/// The run that this process is to make.
pub(crate) struct Job {
    transcript: PathBuf,
    setup: Setup,
}

/// Where a run writes what it notes, as it notes it: whatever becomes of
/// the process, the lines so far are in the file.
pub(crate) struct Sink(File);

impl Sink {
    pub(crate) fn line(&mut self, line: &str) {
        writeln!(self.0, "{line}").expect("a transcript to write to")
    }

    pub(crate) fn started(&mut self) {
        self.line(STARTED)
    }

    pub(crate) fn done(&mut self) {
        self.line(DONE)
    }

    pub(crate) fn panicked(&mut self) {
        self.line(PANICKED)
    }

    pub(crate) fn timed_out(&mut self) {
        self.line(TIMED_OUT)
    }

    pub(crate) fn livelocked(&mut self) {
        self.line(LIVELOCKED)
    }
}

impl Job {
    /// The run this process was started for, if it was started for one.
    pub(crate) fn current() -> Option<Self> {
        let told = env::var(JOB).ok()?;
        let said = |key: &str| {
            let mut lines = told.lines().filter_map(|line| line.split_once('='));
            lines.find(|(said, _)| *said == key).map(|(_, value)| value)
        };
        let setup = Setup {
            root: said("root").map(PathBuf::from),
            world: World::named(said("world")),
            seed: said("seed")?.parse().ok()?,
            pinned: said("pinned").is_some(),
            crowd: said("crowd").is_some(),
            netns: said("netns").is_some(),
        };
        let transcript = said("transcript")?.into();
        Some(Self { transcript, setup })
    }

    // The simulations that have worlds and take a seed are in suites
    // behind features.
    #[allow(dead_code)]
    pub(crate) fn world(&self) -> World {
        self.setup.world
    }

    #[allow(dead_code)]
    pub(crate) fn seed(&self) -> u64 {
        self.setup.seed
    }

    /// Whether Tokio is to get many threads for what blocks.
    pub(crate) fn crowd(&self) -> bool {
        self.setup.crowd
    }

    /// Readies the process for a simulated run: the simulation is a world
    /// of its own, so there is only the transcript to open.
    pub(crate) fn simulated(&self) -> Sink {
        coreless();
        let mut options = OpenOptions::new();
        let file = options.create(true).append(true).open(&self.transcript);
        Sink(file.expect("a transcript to write to"))
    }

    /// Readies the process for a real run. Returns where the run writes
    /// its transcript, and the scratch directory, if the suite has files.
    pub(crate) fn real(&self) -> (Sink, Option<PathBuf>) {
        confine(&self.setup);
        let root = self.setup.root.as_deref().map(scratch);
        (self.simulated(), root)
    }
}

/// Makes `root` the scratch directory of the run, the way a simulated
/// host has its own: by its real path, with the usual mode, and with the
/// usual umask in force. A path that is not absolute starts there.
fn scratch(root: &Path) -> PathBuf {
    // SAFETY: both are about this process, which is here for one run:
    // one swaps a setting of it, the other asks, and neither fails.
    let user = unsafe {
        libc::umask(0o022);
        libc::geteuid()
    };
    let denied = "root is denied nothing: run the real arm as a user";
    assert_ne!(user, 0, "{denied}");
    let root = fs::canonicalize(root).expect("the real path of the scratch directory");
    set_permissions(&root, Permissions::from_mode(0o755)).expect("the usual mode");
    env::set_current_dir(&root).expect("a directory to work in");
    root
}
