# readiness-recomputed: Tokio keeps the readiness that a completion brought until a guard clears it, so a ring that was drained and not cleared is readable at once; turmoil keeps none and counts the completions in the ring at every readable(), so with the ring drained it waits (crates/turmoil-io-uring/src/async_fd.rs:80)
  submit a write: Ok(1)
  readable: Ok(())
  the completion: [5]
- readable, with the ring drained: Ready(Ok(()))
+ readable, with the ring drained: Pending
  readable, once that is cleared: Pending
