# sqe-flags-rejected: real runs a chain of IO_LINK entries in order and cancels what is behind a failure; turmoil completes each entry with IO_LINK with EINVAL, never runs it, and runs the end of the chain on its own (crates/turmoil-io-uring/src/submit.rs:79)
  push write, failure, write, fsync and write: [Ok(()), Ok(()), Ok(()), Ok(()), Ok(())]
  submit write, failure, write, fsync and write: Ok(5)
- write, failure, write, fsync and write: [5, -EBADF, -ECANCELED, -ECANCELED, 5]
- the file: Ok(b"helloworld")
+ write, failure, write, fsync and write: [-EINVAL, -EINVAL, -EINVAL, 0, 5]
+ the file: Ok(b"\x00\x00\x00\x00\x00world")
