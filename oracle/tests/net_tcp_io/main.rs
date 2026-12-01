//! Bytes through a TCP connection: reading, writing, and what a full
//! connection does to a writer.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
