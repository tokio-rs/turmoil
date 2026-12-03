//! Links: hard links and symbolic ones, what `metadata`, `symlink_metadata`,
//! `read_link`, `canonicalize` and `try_exists` make of them, and what
//! becomes of a file that is opened, written, removed, renamed or given
//! permissions through one.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
