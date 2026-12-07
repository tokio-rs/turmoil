# sqe-flags-rejected: real refuses BUFFER_SELECT on an fsync with EOPNOTSUPP, which cancels the write that is linked ahead of it; turmoil completes both entries with EINVAL, the write for IO_LINK and the fsync for BUFFER_SELECT (crates/turmoil-io-uring/src/submit.rs:79)
  push write and fsync: [Ok(()), Ok(())]
  submit write and fsync: Ok(2)
- write and fsync: [-ECANCELED, -EOPNOTSUPP]
+ write and fsync: [-EINVAL, -EINVAL]
  the file: Ok(b"")
