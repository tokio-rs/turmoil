//! A socket before it is a listener or a stream: binding it, setting its
//! options, and making it the one or the other.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net, real_only = "the shim has no TcpSocket");

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
