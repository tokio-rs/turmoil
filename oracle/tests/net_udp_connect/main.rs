//! Connected UDP sockets: what `connect` changes for a socket, who it then
//! hears, and the refusal that a closed port sends back.

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
