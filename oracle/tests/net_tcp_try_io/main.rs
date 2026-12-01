//! Reading and writing a TCP stream without waiting, and waiting for it to
//! be ready: `try_read`, `try_write`, `ready` and their kin.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
