//! An open `File` while its name changes: what a handle reads, writes and
//! tells of a file that is removed, renamed, replaced, cut short or given
//! another mode after it was opened, and a handle on a directory.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
