# readiness-recomputed: Tokio's clear_ready() takes the readiness away until the kernel tells of another completion, whatever the ring still holds; turmoil's does nothing and its readable() counts the completions in the ring, so the one that was left there makes the ring readable at once (crates/turmoil-io-uring/src/async_fd.rs:136)
  submit an entry that fails: Ok(1)
  readable, and cleared: Ready(Ok(()))
- readable, with the completion left: Pending
+ readable, with the completion left: Ready(Ok(()))
  submit another: Ok(1)
  readable then: Ready(Ok(()))
  the completions: [-EBADF, -EBADF]
