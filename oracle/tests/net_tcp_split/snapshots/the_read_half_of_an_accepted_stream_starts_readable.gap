# accepted-not-assumed-ready: tokio (from 1.54) starts a stream that it accepted as readable and writable until an operation would block, so readable() through its read half returns at once with nothing to read; turmoil starts it with no readiness of its own, so readable() waits for its kernel to have bytes (crates/turmoil-net/src/shim/tokio/net/tcp/listener.rs:36)
- readable, with nothing sent: Ready(Ok(()))
+ readable, with nothing sent: Pending
  try_read: Err(WouldBlock)
  readable, after that: Pending
