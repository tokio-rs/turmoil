//! What `metadata` tells of a file, a directory and a link: its kind, its
//! length, its mode and its links, what the permissions are and do, and
//! which of its times move when.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
