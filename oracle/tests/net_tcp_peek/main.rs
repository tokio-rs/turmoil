//! Looking at what a TCP stream holds without taking it: `peek` and
//! `poll_peek`, on a stream and on its read halves.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
