# ready-never-empty: tokio's ready returns once it was woken, with an empty set if a read that would block has cleared the readiness by then; turmoil's looks again at every poll and stays pending while nothing is ready (crates/turmoil-net/src/shim/tokio/net/tcp/stream.rs:242)
  before anything is sent: Pending
  woken: true
  try_read: Ok(b"hello")
  try_read, again: Err(WouldBlock)
- once the bytes are taken: Ready(Ok(EMPTY))
+ once the bytes are taken: Pending
