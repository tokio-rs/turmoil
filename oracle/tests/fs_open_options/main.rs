//! `OpenOptions`: what each combination of its options opens, makes and
//! leaves behind, the mode and the custom flags of an open, the shorthands
//! of `File`, and an open that ends in a symlink.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
