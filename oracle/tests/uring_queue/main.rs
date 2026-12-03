//! The queues of a ring: how large it is, what it is pushed and submitted,
//! and the completions it hands back.

#![cfg(target_os = "linux")]
#![cfg(feature = "io-uring")]

turmoil_oracle::suite!(uring);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
