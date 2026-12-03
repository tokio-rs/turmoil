//! Simulated networking types that mirror `tokio::net`.
//!
//! These are re-exported from [`turmoil_net`]'s tokio shim, which runs
//! a TCP/UDP stack per host. Swap them in for `tokio::net` under test.

pub use turmoil_net::shim::tokio::net::*;
