//! A TCP stream in two halves: `split()` and `into_split()`, and what the
//! halves do apart and together.

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
