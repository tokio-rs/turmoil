//! `rename` and `remove_file`: what each replaces and what each refuses,
//! the tree it leaves either way, and the thread that carries it out.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
