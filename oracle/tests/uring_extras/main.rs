//! What the `io-uring` crate has and the shim does not: nops and chains
//! of them, the flags and the range of an fsync, pushing several entries
//! at once, how full the completion queue is and how large it is built,
//! skipped completions, and a ring split into its parts.
//!
//! Waits with a time out are here too, though the shim has
//! `submit_with_args` and the area `uring_queue` holds it to that: here
//! they wait on nops and on a skipped completion, or on nothing at all.

#![cfg(target_os = "linux")]
#![cfg(feature = "io-uring")]

turmoil_oracle::suite!(uring, real_only = "the shim has no such API");

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
