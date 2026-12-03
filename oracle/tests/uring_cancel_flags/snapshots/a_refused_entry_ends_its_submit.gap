# submit-never-short: real refuses BUFFER_SELECT on an fsync with EOPNOTSUPP as it takes the entry in and ends the submit there, which leaves the write queued; turmoil completes the fsync with EINVAL and goes on to take the rest of the queue, as the kernel does only for a ring set up with SUBMIT_ALL (crates/turmoil-io-uring/src/submit.rs:81)
  push fsync and write: [Ok(()), Ok(())]
- submit fsync and write: Ok(1)
- fsync and write: [-EOPNOTSUPP]
- left in the queue: 1
- submit what was left: Ok(1)
- what was left: [5]
+ submit fsync and write: Ok(2)
+ fsync and write: [-EINVAL, 5]
+ left in the queue: 0
+ submit what was left: Ok(0)
+ what was left: []
  the file: Ok(b"hello")
