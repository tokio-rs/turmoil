//! Bytes through a TCP connection: reading, writing, and what a full
//! connection does to a writer.

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
