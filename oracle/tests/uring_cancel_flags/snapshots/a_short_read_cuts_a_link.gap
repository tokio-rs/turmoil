# sqe-flags-rejected: real runs the read with IO_LINK, and cancels the write behind it when the read comes up short; turmoil completes the read with EINVAL, never runs it, and runs the write on its own (crates/turmoil-io-uring/src/submit.rs:79)
  push read and write: [Ok(()), Ok(())]
  submit read and write: Ok(2)
- read and write: [5, -ECANCELED]
- what was read: b"hello"
- the file: Ok(b"hello")
+ read and write: [-EINVAL, 5]
+ what was read: b"\x00\x00\x00\x00\x00"
+ the file: Ok(b"HELLO")
