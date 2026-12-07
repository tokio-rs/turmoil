# sqe-flags-rejected: the kernel runs a write that is flagged IO_LINK and starts the fsync behind it once the write is done; turmoil completes an entry that carries the flag with EINVAL and never runs it, so no record reaches the log, and each fsync runs as if it stood alone and reports an empty log synced (crates/turmoil-io-uring/src/submit.rs:79)
- each write, and the fsync behind it: [8, 0, 8, 0, 6, 0]
- the log: Ok(b"put a 1\nput b 2\ndel a\n")
+ each write, and the fsync behind it: [-EINVAL, 0, -EINVAL, 0, -EINVAL, 0]
+ the log: Ok(b"")
