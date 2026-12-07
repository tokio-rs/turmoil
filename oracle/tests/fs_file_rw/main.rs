//! The core of a `File`: writing, flushing and reading back, how much one
//! call moves, and what a handle does that is open the other way.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
