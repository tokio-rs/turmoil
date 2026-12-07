# transfer-runs-at-reap: the kernel has done a write before it posts the completion, so the bytes stay in the file when the ring is dropped; turmoil runs a transfer only when its completion is taken off the queue, and a ring that is dropped takes the ones still in it along unrun, so the write is lost (crates/turmoil-io-uring/src/cqueue.rs:113)
  submit: Ok(1)
- the file, with the ring dropped: Ok(b"hello")
+ the file, with the ring dropped: Ok(b"")
