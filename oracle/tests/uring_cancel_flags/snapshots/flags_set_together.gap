# sqe-flags-rejected: real holds the read back as IO_DRAIN and cancels the fsync behind it as IO_LINK; turmoil completes an entry with either flag with EINVAL, never runs it, and runs the fsync on its own (crates/turmoil-io-uring/src/submit.rs:79)
  push write, read and fsync: [Ok(()), Ok(()), Ok(())]
  submit write, read and fsync: Ok(3)
- write, read and fsync: [5, 5, -ECANCELED]
- what was read: b"hello"
+ write, read and fsync: [5, -EINVAL, 0]
+ what was read: b"\x00\x00\x00\x00\x00"
