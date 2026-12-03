# sticky-reset: real reports a reset once, here to the first write, after which writes are broken pipes, where turmoil keeps the error on the connection and reports it on every later write (crates/turmoil-net/src/kernel/tcp.rs:919)
  writable: Pending
  woken: true
  writable, after the reset: Ready(Ok(()))
  try_write: Err(ConnectionReset)
- try_write, again: Err(BrokenPipe)
+ try_write, again: Err(ConnectionReset)
