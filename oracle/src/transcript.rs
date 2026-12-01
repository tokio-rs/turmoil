//! What a case observed, in the order it observed it.

use crate::job::Sink;
use crate::observe::{Observe, Redaction};
use std::path::{Path, PathBuf};

/// How many lines a case may note. One that notes more is one that does
/// not end: it stops here, at the same line on every run.
const NOTES: usize = 1_000;

/// The record of one run of a case: a line for each observation.
///
/// The transcript of the real arm is the snapshot, and the transcript of
/// the simulated arm has to be the same, line for line.
///
/// A note takes the transcript by `&mut`, so one flow of control writes
/// it: what runs beside that flow, in a `join!` or in a task, hands its
/// results over to be noted. The order of the lines is then the order of
/// the case, and not that of a scheduler.
pub struct Transcript {
    sink: Sink,
    redaction: Redaction,
    noted: usize,
}

impl Transcript {
    pub(crate) fn new(sink: Sink, redaction: Redaction) -> Self {
        let noted = 0;
        Self {
            sink,
            redaction,
            noted,
        }
    }

    pub(crate) fn sink(&mut self) -> &mut Sink {
        &mut self.sink
    }

    /// Records an observation as the line `label: value`.
    ///
    /// # Panics
    ///
    /// Panics if the line names the scratch directory, which is another
    /// one on every run: note a path as a path, not as text. Panics at a
    /// thousand lines, which no case that ends comes to.
    pub fn note(&mut self, label: &str, value: impl Observe) {
        let marks = label.starts_with(['#', '!', '=', '+', '-', ' ']) || label.contains('\n');
        assert!(!marks, "a label starts a line of its own: {label:?}");
        assert!(
            self.noted < NOTES,
            "a case notes without end: {NOTES} lines so far"
        );
        self.noted += 1;
        let mut line = format!("{label}: ");
        value.observe(&mut self.redaction, &mut line);
        let root = self.redaction.root().and_then(Path::to_str);
        let leaks = root.is_some_and(|root| line.contains(root));
        assert!(!leaks, "a note names the scratch directory: {line}");
        self.sink.line(&line.replace('\n', "\\n"));
    }

    /// The scratch directory of the case. It is empty when the case
    /// starts, and a transcript shows it as `<root>`.
    ///
    /// # Panics
    ///
    /// Panics in a suite that has no files, like that of the network.
    pub fn root(&self) -> &Path {
        let root = self.redaction.root();
        root.expect("a suite with a scratch directory")
    }

    /// A path in the scratch directory.
    pub fn path(&self, below: impl AsRef<Path>) -> PathBuf {
        self.root().join(below)
    }
}
