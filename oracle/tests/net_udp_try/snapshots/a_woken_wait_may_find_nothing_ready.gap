# ready-never-empty: tokio's ready returns once it was woken, with an empty set if a receive that would block has cleared the readiness by then; turmoil's looks again at every poll and stays pending while nothing is ready (crates/turmoil-net/src/shim/tokio/net/udp.rs:180)
  before a datagram: Pending
  woken: true
  try_recv: Ok(b"hello")
  try_recv again: Err(WouldBlock)
- once the datagram is taken: Ready(Ok(EMPTY))
+ once the datagram is taken: Pending
