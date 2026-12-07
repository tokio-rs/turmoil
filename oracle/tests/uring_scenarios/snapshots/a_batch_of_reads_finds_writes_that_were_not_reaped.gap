# transfer-runs-at-reap: the kernel has done the writes by the time submit_and_wait returns for them, so the reads that are submitted next find what they wrote; turmoil runs a transfer only when its completion is taken off the queue, all sixteen here in an order that it shuffles, so that under every seed of the suite some read runs ahead of the write it came after. With io_latency a read can also be due before its write: turmoil's submit_and_wait does not wait for the writes, which is submit-never-waits, submit.rs:47 (crates/turmoil-io-uring/src/cqueue.rs:113)
  submit_and_wait for the writes: Ok(8)
  submit_and_wait for the reads as well: Ok(8)
  the writes, then the reads: [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000]
- the reads got what was written: true
+ the reads got what was written: false
  the file is the data: Ok(true)
