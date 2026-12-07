# sqe-flags-rejected: the kernel runs a write that is flagged IO_LINK and starts the fsync behind it once the write is done; turmoil completes an entry that carries the flag with EINVAL and never runs it, so the write is lost and the fsync, which runs as if it stood alone, syncs a file without it (crates/turmoil-io-uring/src/submit.rs:79)
- write and fsync: [5, 0]
- the file: Ok(b"hello")
+ write and fsync: [-EINVAL, 0]
+ the file: Ok(b"")
