//! Snapshots of the real arm, and how the simulated arm is held to them.
//!
//! Beside each area's cases is a `snapshots` directory, with two kinds of
//! file in it:
//!
//! - `<case>.snap` is the transcript of the real arm: the oracle. The
//!   lines that start it with `#` say where it was recorded, and from
//!   which cases.
//! - `<case>.gap` is there when the simulation is known to differ. It
//!   starts with the reason, on lines that begin with `#`, and goes on
//!   with the difference: the transcript of both arms, with `-` before
//!   what only the real one has, and `+` before what only turmoil has.
//!
//! The simulated arm passes when its difference from the snapshot is the
//! one on file: none, with no file. So a gap that closes fails, and so
//! does one that changes, on either side of it.

use crate::case::{Case, World};
use crate::job::{End, Outcome};
use std::path::Path;
use std::{env, fs, process, thread};

/// What `TURMOIL_ORACLE` asks of the arm, out of what the arm `takes`.
fn asked(takes: &[&'static str], other: &str) -> Option<&'static str> {
    let set = env::var("TURMOIL_ORACLE").ok();
    let asked = set.filter(|asked| !asked.is_empty())?;
    let taken = takes.iter().find(|takes| **takes == asked);
    let refused = format!("TURMOIL_ORACLE={asked} is not for this arm, which takes {takes:?}");
    Some(taken.unwrap_or_else(|| panic!("{refused}: {other}")))
}

/// How many times the real arm runs a case: `TURMOIL_ORACLE_RUNS`, or
/// `default`.
fn runs(default: usize) -> usize {
    let set = env::var("TURMOIL_ORACLE_RUNS").ok();
    let asked = set.filter(|runs| !runs.is_empty());
    let runs = asked.map(|runs| runs.parse().expect("a number of runs"));
    runs.unwrap_or(default).max(1)
}

/// What the extension of a file starts with while this process writes it.
fn writing() -> String {
    format!("tmp-{}-", process::id())
}

/// Writes a file as a whole: another test never reads half of it.
fn write(path: &Path, content: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let unique = format!("{}{:?}", writing(), thread::current().id());
    let partial = path.with_extension(unique);
    fs::write(&partial, content).unwrap();
    fs::rename(&partial, path).unwrap();
}

/// A file of the snapshots: the lines that start it with `#`, and the
/// rest.
struct Filed {
    notes: Vec<String>,
    body: String,
}

impl Filed {
    fn load(path: &Path) -> Option<Self> {
        let text = fs::read_to_string(path).ok()?;
        let notes = text.lines().take_while(|line| line.starts_with('#'));
        let notes: Vec<_> = notes.map(|line| line[1..].trim().to_owned()).collect();
        let body = text.lines().skip(notes.len());
        let body = body.flat_map(|line| [line, "\n"]).collect();
        Some(Self { notes, body })
    }

    fn save(&self, path: &Path) {
        let notes = self.notes.iter().map(|note| format!("# {note}\n"));
        let text: String = notes.chain([self.body.clone()]).collect();
        write(path, &text);
    }

    /// Whether the notes of a gap say why it is there.
    fn explained(&self) -> bool {
        let reason = self.notes.first().map(String::as_str).unwrap_or_default();
        !reason.is_empty() && !reason.starts_with("TODO")
    }
}

/// The command that records the area of `case`, for a message to give.
fn record(case: Case) -> String {
    let test = "cargo test -p turmoil-oracle --all-features";
    format!(
        "TURMOIL_ORACLE=record {test} --test {} -- --ignored",
        case.area
    )
}

/// The transcript of the real arm, as it was last recorded. It has to be
/// that of the cases as they are now: an oracle for other code is none.
fn recorded(case: Case) -> Filed {
    let path = case.snapshot();
    let (file, record) = (path.display(), record(case));
    let missing = || panic!("{case}: no snapshot at {file}: record it with `{record}`");
    let filed = Filed::load(&path).unwrap_or_else(missing);
    let current = filed.notes.contains(&case.stamp());
    let stale = "is not from the cases as they are now: record the area again";
    assert!(current, "{case}: {file} {stale}, with `{record}`");
    filed
}

/// Whether the real arm is asked to record its snapshots, and not to be
/// held to them.
pub(crate) fn recording() -> bool {
    let other = "`accept` and `show` are for the simulated arm";
    asked(&["record"], other).is_some()
}

/// Runs the real arm of `case`. It is verified against its snapshot, or
/// with `TURMOIL_ORACLE=record` it becomes the snapshot.
///
/// What is recorded has to be what the real system always does. So the
/// case runs several times, each set up as `run` sees fit for its number,
/// and every run has to come to the same transcript. `origin` says where
/// the runs are made.
pub(crate) fn oracle(case: Case, origin: String, run: impl Fn(usize) -> Outcome) {
    let transcript = |index| {
        let outcome = run(index);
        let (so_far, log) = (outcome.transcript(), &outcome.log);
        match outcome.end {
            End::Completed => so_far,
            End::Stopped(how) => panic!("{case}: the real arm {how}, after:\n{so_far}\n{log}"),
        }
    };
    if !recording() {
        return verify(case, &origin, transcript);
    }
    let first = transcript(0);
    for index in 1..runs(10) {
        let again = transcript(index);
        let differs = diff(&first, &again).unwrap_or_default();
        let unstable = format!("{case}: the real arm is unstable, run {index} is not as run 0");
        assert!(again == first, "{unstable}:\n{differs}");
    }
    // A snapshot that holds goes on saying where it was first recorded.
    let held = Filed::load(&case.snapshot()).filter(|filed| filed.body == first);
    let recorded = held.and_then(|held| held.notes.into_iter().next());
    let recorded = recorded.unwrap_or_else(|| format!("recorded on {origin}"));
    let notes = vec![recorded, case.stamp()];
    Filed { notes, body: first }.save(&case.snapshot());
}

/// Holds the real arm to its snapshot. A run that differs is followed by
/// more, to tell an oracle that moved from one that wavers.
fn verify(case: Case, origin: &str, transcript: impl Fn(usize) -> String) {
    let recorded = recorded(case);
    let runs = runs(2);
    let left = |actual: &String| *actual != recorded.body;
    let Some(actual) = (0..runs).map(&transcript).find(left) else {
        return;
    };
    let matches = |index: &usize| transcript(*index) == recorded.body;
    let same = (runs..runs + 4).filter(matches).count();
    let verdict = match same {
        0 => "the oracle has moved, or this machine is not like the one it was recorded on",
        _ => "the case is unstable: some runs still match",
    };
    let differs = diff(&recorded.body, &actual).unwrap_or_default();
    let was = recorded.notes.join(", ");
    panic!("{case}: the real arm left its snapshot: {verdict}\n{was}\nnow on {origin}\n{differs}")
}

/// What the simulation did, going by every run of it. The runs differ
/// only in what a simulation leaves to chance, which the real arm showed
/// to make no difference: so they have to agree, and a simulation whose
/// runs do not gets as far as they do, and stops there.
fn agreed(runs: &[Outcome]) -> String {
    let transcripts: Vec<_> = runs.iter().map(Outcome::transcript).collect();
    let (first, rest) = transcripts.split_first().expect("a run of the simulation");
    if rest.iter().all(|transcript| transcript == first) {
        return first.clone();
    }
    let rest: Vec<Vec<_>> = rest.iter().map(|other| other.lines().collect()).collect();
    let agrees =
        |(index, line): &(usize, &str)| rest.iter().all(|other| other.get(*index) == Some(line));
    let shared = first.lines().enumerate().take_while(agrees);
    let lines = shared.map(|(_, line)| line).chain(["!! unstable"]);
    lines.flat_map(|line| [line, "\n"]).collect()
}

/// What `TURMOIL_ORACLE` asks of the simulated arm.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Gaps {
    /// Holds the simulation to the gaps on file.
    Hold,
    /// Puts the gaps on file as they are now, and takes the ones that
    /// have closed off it.
    Accept,
    /// Holds the simulation to the gaps on file, and prints them.
    Show,
}

impl Gaps {
    pub(crate) fn asked() -> Self {
        let other = "`record` is for the real arm, which runs with `-- --ignored`";
        match asked(&["accept", "show"], other) {
            None => Gaps::Hold,
            Some("accept") => Gaps::Accept,
            Some(_) => Gaps::Show,
        }
    }
}

/// Holds the simulated arm of `case` to the snapshot of the real one, or
/// to the gap that is on file for it. `runs` are those of the case, and
/// `usual` those of the usual world, where it matters what that does now.
///
/// A case in a world of its own goes by the gap of the usual world, when
/// it differs in the same way and has no gap of its own on file. To put
/// its gap on file, it looks at what the usual world does and not at the
/// file of that, which the test of the usual world is writing meanwhile.
pub(crate) fn subject(case: Case, gaps: Gaps, runs: Vec<Outcome>, usual: Option<Vec<Outcome>>) {
    let recorded = recorded(case).body;
    let differs = diff(&recorded, &agreed(&runs));
    let path = case.gap();
    let own = Filed::load(&path);
    let said_already = |usual: &Option<String>| differs.is_some() && *usual == differs;
    let usual = match usual.map(|usual| diff(&recorded, &agreed(&usual))) {
        Some(usual) if said_already(&usual) => {
            // The gap of the usual world says it.
            return own.map_or((), |_| fs::remove_file(&path).unwrap());
        }
        Some(_) => None,
        None if case.world == World::Usual => None,
        None => {
            Filed::load(&case.usual().gap()).filter(|usual| Some(&usual.body) == differs.as_ref())
        }
    };
    let accept = gaps == Gaps::Accept;
    let file = path.display();
    let log = runs.first().map_or("", |run| run.log.as_str());
    match (own.or(usual), differs) {
        (None, None) => {}
        (Some(_), None) if accept => fs::remove_file(&path).unwrap(),
        (Some(_), None) => panic!("{case}: the gap has closed, remove {file}"),
        (None, Some(body)) if accept => {
            let notes = vec!["TODO: say why the simulation differs".to_owned()];
            Filed { notes, body }.save(&path)
        }
        (None, Some(differs)) => panic!("{case}: turmoil differs from real:\n{differs}\n{log}"),
        (Some(gap), Some(body)) if gap.body != body && accept => {
            let was = gap.notes.join(" ");
            let notes = vec![format!("TODO: the gap has changed. It was: {was}")];
            Filed { notes, body }.save(&path)
        }
        (Some(gap), Some(differs)) if gap.body != differs => {
            let was = gap.body;
            panic!("{case}: the gap in {file} has changed, from:\n{was}to:\n{differs}\n{log}")
        }
        (Some(gap), Some(differs)) if !gap.explained() => {
            panic!("{case}: the gap on file has no reason yet:\n{differs}\n{log}")
        }
        (Some(gap), Some(differs)) if gaps == Gaps::Show => {
            eprintln!("{case}: {}\n{differs}", gap.notes.join(" "))
        }
        (Some(_), Some(_)) => {}
    }
}

/// How `new` differs from `old`, if it does: every line of both, with `-`
/// before a line only `old` has and `+` before one only `new` has.
fn diff(old: &str, new: &str) -> Option<String> {
    let (old, new): (Vec<_>, Vec<_>) = (old.lines().collect(), new.lines().collect());
    // The length of the longest common subsequence of what is left of
    // each side.
    let mut common = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            common[i][j] = match old[i] == new[j] {
                true => common[i + 1][j + 1] + 1,
                false => common[i + 1][j].max(common[i][j + 1]),
            };
        }
    }
    let mut lines = String::new();
    let (mut i, mut j) = (0, 0);
    while i < old.len() || j < new.len() {
        let same = i < old.len() && j < new.len() && old[i] == new[j];
        let gone = i < old.len() && (j == new.len() || common[i + 1][j] >= common[i][j + 1]);
        let (mark, line) = match (same, gone) {
            (true, _) => ("  ", old[i]),
            (false, true) => ("- ", old[i]),
            (false, false) => ("+ ", new[j]),
        };
        lines.extend([mark, line, "\n"]);
        i += usize::from(same || gone);
        j += usize::from(same || !gone);
    }
    (old != new).then_some(lines)
}

/// Fails on a file among the snapshots of `area` that no test of the arm
/// reads: one that belongs to none of its `cases`, or that is of none of
/// the `kinds` the arm goes by. A case that was renamed, or removed,
/// leaves its oracle behind, and nothing else would tell.
#[doc(hidden)]
pub fn strays(area: &str, cases: &[&str], kinds: &[&str]) {
    let Ok(entries) = fs::read_dir(Case::snapshots(area)) else {
        return;
    };
    // What another test of this process is writing right now is on its
    // way to the name of a case. What a process that is gone left half
    // written is a stray.
    let writing = format!(".{}", writing());
    for entry in entries {
        let name = entry.unwrap().file_name().into_string().unwrap();
        let (case, kind) = name.split_once('.').unwrap_or((&name, ""));
        let read = kinds.contains(&kind) && cases.contains(&case);
        let stray = format!("{area}: no test reads {name} among the snapshots");
        assert!(read || name.contains(&writing), "{stray}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_diff_marks_the_lines_that_differ() {
        let differs = diff("a: 1\nb: 2\nc: 3\n", "a: 1\nb: 9\nc: 3\nd: 4\n");
        let expected = "  a: 1\n- b: 2\n+ b: 9\n  c: 3\n+ d: 4\n";
        assert_eq!(differs.as_deref(), Some(expected));
        assert_eq!(diff("a: 1\n", "a: 1\n"), None);
    }

    fn outcome(lines: &[&str], end: End) -> Outcome {
        let lines = lines.iter().map(|line| (*line).to_owned()).collect();
        let log = String::new();
        Outcome { lines, end, log }
    }

    #[test]
    fn a_run_that_stopped_says_so_last() {
        let stopped = outcome(&["a: 1"], End::Stopped("panicked"));
        assert_eq!(stopped.transcript(), "a: 1\n!! panicked\n");
    }

    #[test]
    fn runs_that_differ_stop_where_they_do() {
        let runs = [
            outcome(&["a: 1", "b: 2"], End::Completed),
            outcome(&["a: 1", "b: 3"], End::Completed),
        ];
        assert_eq!(agreed(&runs), "a: 1\n!! unstable\n");
        assert_eq!(agreed(&runs[..1]), "a: 1\nb: 2\n");
    }

    #[test]
    fn a_gap_is_explained_by_a_reason_that_is_one() {
        let gap = |notes: &[&str]| {
            let notes = notes.iter().map(|note| (*note).to_owned()).collect();
            let body = String::new();
            Filed { notes, body }.explained()
        };
        assert!(gap(&[
            "no-icmp: the shim sends none. A TODO in the shim says so"
        ]));
        assert!(!gap(&["TODO: say why the simulation differs"]));
        assert!(!gap(&[""]));
        assert!(!gap(&[]));
    }
}
