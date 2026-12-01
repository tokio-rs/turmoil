//! The functions that take a path and do it all: `read`, `write`,
//! `read_to_string` and `copy`, what they leave behind, and how they fail.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
