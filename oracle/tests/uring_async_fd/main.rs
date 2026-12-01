//! The readiness of a ring, through an `AsyncFd`.

#![cfg(feature = "io-uring")]

turmoil_oracle::suite!(uring);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
