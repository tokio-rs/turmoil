//! How a TCP connection ends: a shutdown, a peer that drops, and a reset.

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
