# transfer-runs-at-reap: real has done a read before it posts the completion, where turmoil runs a transfer only when its completion is taken off the queue, so the buffer stays untouched until then (crates/turmoil-io-uring/src/cqueue.rs:113)
- the buffer, with the read complete: b"3456"
+ the buffer, with the read complete: b"...."
  the read, reaped: [4]
  the buffer then: b"3456"
