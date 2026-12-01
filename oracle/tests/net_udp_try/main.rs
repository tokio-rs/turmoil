//! A UDP socket without waiting: `try_*`, peeking, and what tells that it is
//! ready.

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
