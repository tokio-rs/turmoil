# sqe-flags-rejected: real runs a chain of IO_HARDLINK entries in order, past the one that fails; turmoil completes each entry with IO_HARDLINK with EINVAL, never runs it, and runs the end of the chain on its own (crates/turmoil-io-uring/src/submit.rs:79)
  push failure, write and read: [Ok(()), Ok(()), Ok(())]
  submit failure, write and read: Ok(3)
- failure, write and read: [-EBADF, 5, 5]
- what was read: b"hello"
+ failure, write and read: [-EINVAL, -EINVAL, 0]
+ what was read: b"\x00\x00\x00\x00\x00"
