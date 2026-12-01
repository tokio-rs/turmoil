//! Cancels through a ring, and the flags of its entries.

#![cfg(target_os = "linux")]
#![cfg(feature = "io-uring")]

turmoil_oracle::suite!(uring);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
