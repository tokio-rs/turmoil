//! The methods of `tokio::net` that the shim does not have yet.

turmoil_oracle::suite!(net, real_only = "the shim has no such methods");

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
