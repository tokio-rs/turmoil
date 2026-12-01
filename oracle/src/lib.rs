//! Oracle tests for turmoil: the simulated `tokio::net`, `tokio::fs` and
//! io_uring, held to what the real ones do.
//!
//! A case is a behavioural example, written once against the real API. It
//! is compiled twice, into two arms:
//!
//! - the **real** arm runs it on real Tokio, and what it observes is
//!   recorded as a snapshot: the oracle;
//! - the **simulated** arm runs the same source with turmoil's types in
//!   place of the real ones, and has to observe the same.
//!
//! See the README of this crate for how to write a case and how to run
//! the arms.

mod case;
// The real arm is one of Linux, and so is what readies a thread for it.
#[cfg_attr(not(target_os = "linux"), path = "elsewhere.rs")]
mod confine;
mod job;
mod judge;
mod observe;
mod pace;
mod run;
mod transcript;

#[cfg(feature = "fs")]
pub mod fs;
pub mod net;
#[cfg(feature = "io-uring")]
pub mod uring;

pub use case::{Case, World};
pub use judge::strays;
pub use observe::{Bytes, Dbg, Observe, Octal, Port, Redaction, Ret};
pub use pace::{settle, soon};
pub use transcript::Transcript;

/// Declares the arms of an area, in the `main.rs` of its test target. Each
/// arm is the `cases.rs` beside it, compiled against the names of that arm
/// of the suite: `suite!(net)`, `suite!(fs)` or `suite!(uring)`.
///
/// An area about something the simulation has no API for yet says so:
/// `suite!(net, real_only = "the shim has no TcpSocket")`. It has the real
/// arm alone, whose snapshots are what the simulation is to do once it can.
#[macro_export]
macro_rules! suite {
    ($suite:ident) => {
        // First, for an editor to resolve the names of a case against the
        // simulation: that is the arm an API may be missing from.
        $crate::suite!(@arm $suite sim sim);
        $crate::suite!(@arm $suite real real);
    };
    ($suite:ident, real_only = $why:literal) => {
        $crate::suite!(@arm $suite real real_only);

        #[test]
        #[ignore = $why]
        fn sim() {}
    };
    (@arm $suite:ident real $names:ident) => {
        // The oracle is Linux.
        #[cfg(target_os = "linux")]
        $crate::suite!(@module $suite real $names);
    };
    (@arm $suite:ident sim $names:ident) => {
        $crate::suite!(@module $suite sim $names);
    };
    (@module $suite:ident $arm:ident $names:ident) => {
        // The cases are beside `main.rs`, not in a directory of the arm.
        #[path = "."]
        mod $arm {
            #[allow(unused_imports)]
            use $crate::$suite::$names::*;

            // Each arm is the same cases, compiled against its own names,
            // and may not need every import of theirs. A case that no
            // `cases!` lists would run in neither.
            #[allow(clippy::duplicate_mod, unused_imports)]
            #[deny(dead_code)]
            #[path = "cases.rs"]
            mod cases;
        }
    };
}

/// The `cases!` of a real arm: a test for each case named, which checks
/// the real system against the snapshot, or records it. These run when
/// asked for, with `--ignored`.
///
/// A case that holds the one thread Tokio is given for what blocks, to
/// show what is in flight, is marked: `#[one_thread] name`. The runs of
/// any other case take turns between that one thread and many.
#[macro_export]
macro_rules! real_cases {
    ($($(#[$mark:ident])? $name:ident),* $(,)?) => {
        mod check {
            $(
                #[test]
                #[ignore = "the real arm: `-- --ignored` verifies it, TURMOIL_ORACLE=record records it"]
                fn $name() {
                    let case = $crate::case!($name $(, $mark: true)?);
                    super::super::run(case, super::$name);
                }
            )*
        }
    };
}

/// The `cases!` of a real arm that has no simulated one beside it.
#[macro_export]
macro_rules! real_only_cases {
    ($($(#[$mark:ident])? $name:ident),* $(,)?) => {
        $crate::real_cases!($($(#[$mark])? $name),*);
        // No simulation is held to a gap here.
        $crate::no_strays!(["snap"]; $($name),*);
    };
}

/// The `cases!` of a simulated arm: a test for each case named, which
/// holds the simulation to the snapshot.
#[macro_export]
macro_rules! sim_cases {
    ($($(#[$mark:ident])? $name:ident),* $(,)?) => {
        $crate::sim_tests!(check, Usual; $($name),*);
        $crate::no_strays!(["snap", "gap"]; $($name),*);
    };
}

/// The `cases!` of a simulated arm with files: as [`sim_cases!`], and each
/// case once more in a world where a disk takes its time.
#[macro_export]
macro_rules! disk_sim_cases {
    ($($(#[$mark:ident])? $name:ident),* $(,)?) => {
        $crate::sim_tests!(check, Usual; $($name),*);
        $crate::sim_tests!(latency, Latency; $($name),*);
        $crate::no_strays!(["snap", "gap", "latency.gap"]; $($name),*);
    };
}

/// A test for each case named, in a world of the simulation.
#[doc(hidden)]
#[macro_export]
macro_rules! sim_tests {
    ($module:ident, $world:ident; $($name:ident),*) => {
        mod $module {
            $(
                #[test]
                fn $name() {
                    let case = $crate::case!($name, world: $crate::World::$world);
                    super::super::run(case, super::$name);
                }
            )*
        }
    };
}

/// A test that every file among the snapshots of the area is one that a
/// test of the arm reads: of one of the kinds given, for a case named.
#[doc(hidden)]
#[macro_export]
macro_rules! no_strays {
    ($kinds:expr; $($name:ident),*) => {
        #[test]
        fn no_strays() {
            $crate::strays(env!("CARGO_CRATE_NAME"), &[$(stringify!($name)),*], &$kinds);
        }
    };
}

/// The case named, in the area that is the test target being compiled,
/// with the fields given set apart from the usual.
#[doc(hidden)]
#[macro_export]
macro_rules! case {
    ($name:ident $(, $field:ident: $value:expr)?) => {
        $crate::Case {
            $($field: $value,)?
            ..$crate::Case {
                area: env!("CARGO_CRATE_NAME"),
                name: stringify!($name),
                test: concat!(module_path!(), "::", stringify!($name)),
                scratch: env!("CARGO_TARGET_TMPDIR"),
                source: include_str!("cases.rs"),
                world: $crate::World::Usual,
                one_thread: false,
            }
        }
    };
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::path::Path;

    /// What `suite!` cannot see to for an area. rustfmt finds a file by
    /// the `mod` that declares it, and looks for none in a macro. A suite
    /// behind a feature is not there to name without it. And an area goes
    /// by the name of its crate, which has no hyphen.
    #[test]
    fn every_area_is_declared_in_full() {
        let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
        for area in fs::read_dir(tests).unwrap() {
            let area = area.unwrap().path();
            let name = area.file_name().unwrap().to_string_lossy().into_owned();
            let main = fs::read_to_string(area.join("main.rs")).unwrap_or_default();
            let has = |line: &str| main.contains(line);
            assert!(!name.contains('-'), "{name}: an area is named like a crate");
            let shown = has("#[cfg(rustfmt)]\nmod cases;");
            assert!(shown, "{name}: main.rs hides the cases from rustfmt");
            let gates = [("suite!(fs", "fs"), ("suite!(uring", "io-uring")];
            for (suite, feature) in gates {
                let gated = !has(suite) || has(&format!("#![cfg(feature = \"{feature}\")]"));
                assert!(gated, "{name}: main.rs is not behind the feature {feature}");
            }
        }
    }
}
