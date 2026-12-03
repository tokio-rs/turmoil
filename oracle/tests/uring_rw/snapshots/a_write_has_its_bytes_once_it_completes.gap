# transfer-runs-at-reap: real has copied the bytes of a write before it posts the completion, where turmoil runs the write only when its completion is taken off the queue and writes what the buffer holds by then (crates/turmoil-io-uring/src/cqueue.rs:113)
  the write, reaped with its buffer changed: [5]
- the file: Ok(b"hello")
+ the file: Ok(b"HELLO")
