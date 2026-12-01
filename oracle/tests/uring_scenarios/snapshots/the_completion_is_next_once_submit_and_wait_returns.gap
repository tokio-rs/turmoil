# completion-handle-needs-sync: io-uring's CompletionQueue loads the tail of the queue as the handle is made, so the completion that submit_and_wait waited for is its next; turmoil's starts with nothing visible, and next() is None until sync(). With io_latency a handle that looked would find nothing either: turmoil's submit_and_wait does not wait for the completion, which is submit-never-waits, submit.rs:47 (crates/turmoil-io-uring/src/cqueue.rs:76)
  submit_and_wait: Ok(1)
- the next completion, by user_data and result: Some((66, 5))
+ the next completion, by user_data and result: None
  the buffer: b"hello..."
