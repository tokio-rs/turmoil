# sqe-flags-rejected: real finds no buffer provided for the read to pick and fails it with ENOBUFS; turmoil rejects BUFFER_SELECT itself, with EINVAL (crates/turmoil-io-uring/src/submit.rs:79)
  push read: [Ok(())]
  submit read: Ok(1)
- read: [-ENOBUFS]
+ read: [-EINVAL]
  the buffer: b"\x00\x00\x00\x00\x00"
