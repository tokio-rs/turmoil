//! The options of a TCP socket: `nodelay` and `ttl`, on streams and on
//! listeners.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
