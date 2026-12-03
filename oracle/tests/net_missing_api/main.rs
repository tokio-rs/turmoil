//! The methods of `tokio::net` that the shim does not have yet.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net, real_only = "the shim has no such methods");

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
