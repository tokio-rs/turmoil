//! What the API takes as an address: every form of one, names, and text
//! that is neither.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
