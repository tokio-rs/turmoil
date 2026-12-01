//! Paths at the edges: the empty path, slashes and dots, the longest name
//! and the longest path, a NUL byte, a name that is no text, a path through
//! a file, a path that is not absolute, and trees as deep as they get.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
