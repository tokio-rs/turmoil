//! Small programs on a ring, end to end: batches of writes and the reads
//! that check them, a write-ahead log, work that goes through a small
//! ring in rounds, several files on one ring, completions taken without
//! an `AsyncFd` and without a `sync()`, a ring worked by a thread of its
//! own and by a driver, and rings dropped with completions still in them.

#![cfg(target_os = "linux")]
#![cfg(feature = "io-uring")]

turmoil_oracle::suite!(uring);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
