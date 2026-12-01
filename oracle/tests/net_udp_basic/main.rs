//! Datagrams between UDP sockets: binding, `send_to` and `recv_from`.

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
