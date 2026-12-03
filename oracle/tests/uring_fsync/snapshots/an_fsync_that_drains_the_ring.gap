# sqe-flags-rejected: the kernel holds an fsync that is flagged IO_DRAIN back until all that was submitted before it has completed, and then runs it; turmoil completes an entry that carries the flag with EINVAL and never runs it (crates/turmoil-io-uring/src/submit.rs:79)
- two writes and the fsync: [5, 5, 0]
+ two writes and the fsync: [5, 5, -EINVAL]
  the file: Ok(b"helloworld")
