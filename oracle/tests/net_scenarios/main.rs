//! Small programs, end to end: servers with a task for each connection,
//! protocols of lines and of frames, a proxy, and requests over UDP that
//! are asked again.

#![cfg(target_os = "linux")]

turmoil_oracle::suite!(net);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
