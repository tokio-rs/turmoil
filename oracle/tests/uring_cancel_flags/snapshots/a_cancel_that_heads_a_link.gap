# sqe-flags-rejected: real takes IO_LINK on a cancel, whose ENOENT cuts the link and cancels the write; turmoil completes an entry with IO_LINK with EINVAL, and runs the write behind it on its own (crates/turmoil-io-uring/src/submit.rs:79)
  push cancel and write: [Ok(()), Ok(())]
  submit cancel and write: Ok(2)
- cancel and write: [-ENOENT, -ECANCELED]
- the file: Ok(b"")
+ cancel and write: [-EINVAL, 5]
+ the file: Ok(b"hello")
