//! The readiness of a ring, through an `AsyncFd`.

#![cfg(target_os = "linux")]
#![cfg(feature = "io-uring")]

turmoil_oracle::suite!(uring);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
