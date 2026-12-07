# sqe-flags-rejected: real starts an entry with IO_DRAIN once all that was submitted before it has completed; turmoil completes it with EINVAL and never runs it (crates/turmoil-io-uring/src/submit.rs:79)
  push write and read: [Ok(()), Ok(())]
  submit write and read: Ok(2)
- write and read: [5, 5]
- what was read: b"hello"
+ write and read: [5, -EINVAL]
+ what was read: b"\x00\x00\x00\x00\x00"
