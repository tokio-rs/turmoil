# transfer-runs-at-reap: real has done each transfer before it posts the completion, so every read finds the write that completed before it was submitted, where turmoil runs all twenty only when they are reaped, in an order it shuffles, and reads run ahead of their writes (crates/turmoil-io-uring/src/cqueue.rs:113)
  ten times a write of a byte, then a read of it: [1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1, 1]
- each read found the write before it: true
+ each read found the write before it: false
  the file: Ok(b"abcdefghij")
