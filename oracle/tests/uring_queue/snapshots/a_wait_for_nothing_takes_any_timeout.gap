# timeout-validated: the kernel does not look at the timeout of a submit that waits for nothing, and takes a second of nanoseconds for a second when it does wait; turmoil fails a timeout of that many nanoseconds with InvalidInput before it submits (crates/turmoil-io-uring/src/submit.rs:62)
  a millisecond: Ok(0)
- a second of nanoseconds: Ok(0)
+ a second of nanoseconds: Err(InvalidInput)
