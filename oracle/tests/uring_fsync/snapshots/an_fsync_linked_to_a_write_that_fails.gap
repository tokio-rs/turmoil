# sqe-flags-rejected: the kernel fails the write with its own error, EBADF, and cancels the fsync that is linked behind it with ECANCELED; turmoil completes the entry that carries IO_LINK with EINVAL without looking at what it is, and runs the fsync as if it stood alone (crates/turmoil-io-uring/src/submit.rs:79)
- write and fsync: [-EBADF, -ECANCELED]
+ write and fsync: [-EINVAL, 0]
  the file: Ok(b"hello")
