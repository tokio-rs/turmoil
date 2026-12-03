//! Small programs, end to end: a file saved by renaming a temporary one
//! over it, logs that are appended to, tailed and rotated, a write-ahead
//! log, a tree walked and copied, files copied and buffered, a table of
//! records, and several files at once.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
