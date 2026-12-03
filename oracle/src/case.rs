//! What a test of the suite is about.

use crate::observe::fnv;
use std::fmt::{self, Display};
use std::path::{Path, PathBuf};

/// A world that a simulation runs a case in.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum World {
    /// The simulation as turmoil has it unless told otherwise.
    Usual,
    /// A disk that takes its time: `FsConfig::io_latency`.
    Latency,
}

impl World {
    /// The name a world of its own goes by, in the name of a file and in
    /// what a run is told.
    pub(crate) fn name(self) -> Option<&'static str> {
        match self {
            World::Usual => None,
            World::Latency => Some("latency"),
        }
    }

    pub(crate) fn named(name: Option<&str>) -> Self {
        match name {
            None => World::Usual,
            Some("latency") => World::Latency,
            Some(other) => panic!("no world is called {other}"),
        }
    }
}

/// A case of an area, as one test runs it. The `cases!` of an arm makes
/// one for each test.
#[derive(Clone, Copy)]
pub struct Case {
    /// The area: a test target, and its directory under `tests`.
    #[doc(hidden)]
    pub area: &'static str,
    #[doc(hidden)]
    pub name: &'static str,
    /// The test, by its path in the crate of the test target.
    #[doc(hidden)]
    pub test: &'static str,
    /// A directory of the build, for files on a second filesystem.
    #[doc(hidden)]
    pub scratch: &'static str,
    /// The source of the cases of the area.
    #[doc(hidden)]
    pub source: &'static str,
    /// The world the simulation is in.
    #[doc(hidden)]
    pub world: World,
    /// Whether the real arm always gives Tokio one thread for what
    /// blocks: the case holds that thread, to show what is in flight.
    #[doc(hidden)]
    pub one_thread: bool,
}

impl Display for Case {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}::{}", self.area, self.name)?;
        let world = self.world.name();
        world.map_or(Ok(()), |world| write!(f, " ({world})"))
    }
}

impl Case {
    /// Where the snapshots of an area are.
    pub(crate) fn snapshots(area: &str) -> PathBuf {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        tests.join(area).join("snapshots")
    }

    /// What the real arm observed.
    pub(crate) fn snapshot(&self) -> PathBuf {
        Self::snapshots(self.area).join(format!("{}.snap", self.name))
    }

    /// How the simulation is known to differ, in the world of this case.
    pub(crate) fn gap(&self) -> PathBuf {
        let world = self.world.name().map(|world| format!(".{world}"));
        let name = format!("{}{}.gap", self.name, world.unwrap_or_default());
        Self::snapshots(self.area).join(name)
    }

    /// The same case, in the usual world.
    pub(crate) fn usual(self) -> Self {
        let world = World::Usual;
        Self { world, ..self }
    }

    /// The name that the test harness knows the test by.
    pub(crate) fn test(&self) -> &'static str {
        let (_crate, test) = self.test.split_once("::").expect("a path in a crate");
        test
    }

    /// What a snapshot says of the cases it was recorded from: a digest
    /// of their code. A comment and the layout are not code, so a snapshot
    /// outlives a change to those.
    pub(crate) fn stamp(&self) -> String {
        let code = self.source.lines().map(str::trim);
        let code = code.filter(|line| !line.starts_with("//"));
        let code: String = code.flat_map(str::split_whitespace).collect();
        format!("from cases {:016x}", fnv(code.as_bytes()))
    }
}
