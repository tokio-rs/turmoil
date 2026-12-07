# completion-handle-needs-sync: io-uring's CompletionQueue loads the tail of the queue as the handle is made, so a new handle has all that completed before it; turmoil's starts with nothing visible until sync(), while its AsyncFd finds the ring readable every time, so the loop goes round for ever without a wait in which simulated time could pass (crates/turmoil-io-uring/src/cqueue.rs:76)
  submit: Ok(4)
- the writes: [4, 4, 4, 4]
- the file: Ok(b"aaaabbbbccccdddd")
+ !! hung
