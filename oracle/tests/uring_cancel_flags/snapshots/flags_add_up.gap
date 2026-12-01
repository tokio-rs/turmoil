# entry-flags-replace: real adds the flags of a second Entry::flags call to those the entry has, so the entry stays linked and its failure cancels the write; turmoil replaces them, which leaves ASYNC alone and the write to run (crates/turmoil-io-uring/src/squeue.rs:48)
  push failure and write: [Ok(()), Ok(())]
  submit failure and write: Ok(2)
- failure and write: [-EBADF, -ECANCELED]
- the file: Ok(b"")
+ failure and write: [-EBADF, 5]
+ the file: Ok(b"hello")
