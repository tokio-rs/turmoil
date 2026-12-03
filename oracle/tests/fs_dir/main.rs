//! Directories: making one, alone or with those on the way to it, removing
//! one, empty or with all it holds, and listing one: what a listing has,
//! when it reads it, and what an entry tells of the name it stands for.

#![cfg(target_os = "linux")]
#![cfg(feature = "fs")]

turmoil_oracle::suite!(fs);

// For rustfmt, which finds no module in a macro.
#[cfg(rustfmt)]
mod cases;
