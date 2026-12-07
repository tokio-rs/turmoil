//! How a TCP connection comes to be: binding, listening, connecting and
//! accepting, and the addresses that both ends tell.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
