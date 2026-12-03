# failure-takes-latency: the kernel fails a transfer on a descriptor that is not open as it is submitted, so its completion is in the queue when submit() returns; with io_latency turmoil gives every transfer the latency of a disk before it looks at the descriptor (crates/turmoil-io-uring/src/submit.rs:86)
  submit: Ok(2)
- completions in the queue: 2
+ completions in the queue: 0
  user_data, result, flags: [(1, -EBADF, 0), (2, -EBADF, 0)]
