# transfer-runs-at-reap: real has done a write before it posts the completion, where turmoil runs the write only when its completion is taken off the queue, so the file is unchanged until then (crates/turmoil-io-uring/src/cqueue.rs:113)
- the file, with the write complete: Ok(b"hello")
+ the file, with the write complete: Ok(b"")
  the write, reaped: [5]
  the file then: Ok(b"hello")
