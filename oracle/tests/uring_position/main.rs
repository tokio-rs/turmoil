//! The position of a file, which a transfer at offset -1 goes by: how the
//! ring moves it, with `std` and with offsets of their own in between,
//! through descriptors that append, and up to the greatest offset.

#![cfg(target_os = "linux")]
#![cfg(feature = "io-uring")]

turmoil_oracle::suite!(uring);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
