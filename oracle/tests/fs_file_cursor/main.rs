//! Where a `File` reads and writes: seeks from the start, the cursor and
//! the end, the cursor after reads, writes and `set_len`, append mode, the
//! cursor that a clone shares, and the way to a `std` file and back.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
