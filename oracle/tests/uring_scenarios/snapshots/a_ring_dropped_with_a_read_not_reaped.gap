# transfer-runs-at-reap: the kernel has done a read, and filled its buffer, before it posts the completion; turmoil runs a transfer only when its completion is taken off the queue, and a ring that is dropped takes the ones still in it along unrun, so the buffer is never filled (crates/turmoil-io-uring/src/cqueue.rs:113)
  submit: Ok(1)
- the buffer, with the ring dropped: b"3456"
+ the buffer, with the ring dropped: b"...."
