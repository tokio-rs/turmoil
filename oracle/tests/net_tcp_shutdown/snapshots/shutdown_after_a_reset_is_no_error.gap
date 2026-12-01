# shutdown-reports-reset: real shutdown of a connection that was reset is no error (shutdown(2) says ENOTCONN, which tokio takes for done) and leaves the reset to the next read, where turmoil's shutdown fails with the reset (crates/turmoil-net/src/kernel/tcp.rs:987)
- shutdown: Ok(())
+ shutdown: Err(ConnectionReset)
  read: Err(ConnectionReset)
