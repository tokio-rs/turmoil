//! The options of a UDP socket, the broadcasts it may send and the
//! multicast groups it joins and leaves, on a host with nothing but a
//! loopback.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
