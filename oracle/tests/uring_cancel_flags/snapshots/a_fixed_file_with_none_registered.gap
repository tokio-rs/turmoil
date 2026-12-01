# sqe-flags-rejected: real looks the descriptor up among the registered files, finds none and fails the read with EBADF; turmoil rejects FIXED_FILE itself, with EINVAL (crates/turmoil-io-uring/src/submit.rs:79)
  push read: [Ok(())]
  submit read: Ok(1)
- read: [-EBADF]
+ read: [-EINVAL]
  the buffer: b"\x00\x00\x00\x00\x00"
