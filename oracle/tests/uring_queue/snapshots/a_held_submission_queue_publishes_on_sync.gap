# submission-handle-is-live: io-uring's SubmissionQueue is a view that publishes its pushes, and learns what the kernel took, at sync() or drop; turmoil's pushes straight into the ring and counts what is there now, and its sync() does nothing (crates/turmoil-io-uring/src/squeue.rs:179)
  push: Ok(())
- submit, before a sync: Ok(0)
- submit, after it: Ok(1)
- entries queued, before another sync: 1
+ submit, before a sync: Ok(1)
+ submit, after it: Ok(0)
+ entries queued, before another sync: 0
  entries queued, after it: 0
  what completed: [1]
