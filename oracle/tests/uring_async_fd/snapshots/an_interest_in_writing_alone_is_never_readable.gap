# interest-ignored: Tokio tells an AsyncFd of the events it was made with an interest in, so one with an interest in writing alone never hears of a completion and its readable() goes on waiting; turmoil's with_interest() does not look at the interest, and the ring is readable (crates/turmoil-io-uring/src/async_fd.rs:38)
  submit an entry that fails: Ok(1)
- readable: Pending
+ readable: Ready(Ok(()))
  the completion: [-EBADF]
