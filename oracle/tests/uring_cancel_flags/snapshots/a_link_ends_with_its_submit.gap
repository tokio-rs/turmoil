# sqe-flags-rejected: real runs an entry with IO_LINK that ends its submit as a chain of one, which here fails with EBADF; turmoil completes it with EINVAL (crates/turmoil-io-uring/src/submit.rs:79)
  submit the failure: Ok(1)
  submit the write: Ok(1)
- failure and write: [-EBADF, 5]
+ failure and write: [-EINVAL, 5]
  the file: Ok(b"hello")
