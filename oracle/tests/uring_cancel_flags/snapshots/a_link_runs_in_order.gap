# sqe-flags-rejected: real runs a chain of IO_LINK entries in order, so the read sees the write; turmoil completes each entry with IO_LINK with EINVAL, never runs it, and runs the read on its own (crates/turmoil-io-uring/src/submit.rs:79)
  push write, fsync and read: [Ok(()), Ok(()), Ok(())]
  submit write, fsync and read: Ok(3)
- write, fsync and read: [5, 0, 5]
- what was read: b"hello"
+ write, fsync and read: [-EINVAL, -EINVAL, 0]
+ what was read: b"\x00\x00\x00\x00\x00"
