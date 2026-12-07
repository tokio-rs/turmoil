# completion-handle-needs-sync: io-uring's CompletionQueue loads the tail of the queue as the handle is made, so it sees what completed before it without a sync(); turmoil's starts with nothing visible, until sync() (crates/turmoil-io-uring/src/cqueue.rs:76)
  submit: Ok(2)
- completions, empty: (2, false)
- taken: [1, 2]
- taken after a sync: []
+ completions, empty: (0, true)
+ taken: []
+ taken after a sync: [1, 2]
