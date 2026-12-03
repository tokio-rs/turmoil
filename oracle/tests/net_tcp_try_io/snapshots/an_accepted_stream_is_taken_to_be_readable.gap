# accepted-not-assumed-ready: tokio (from 1.54) starts a stream that it accepted as readable and writable until an operation would block, so ready tells READABLE and readable returns at once with nothing to read; turmoil starts it with no readiness of its own, so both tell what its kernel has (crates/turmoil-net/src/shim/tokio/net/tcp/listener.rs:36)
  the connecting end: Ready(Ok(WRITABLE))
- the accepted end: Ready(Ok(READABLE | WRITABLE))
- readable: Ready(Ok(()))
+ the accepted end: Ready(Ok(WRITABLE))
+ readable: Pending
  try_read: Err(WouldBlock)
  readable, after that: Pending
  ready, after that: Ready(Ok(WRITABLE))
