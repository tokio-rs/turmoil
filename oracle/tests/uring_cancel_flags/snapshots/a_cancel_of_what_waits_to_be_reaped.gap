# cancel-finds-unreaped: real has run the write by the time its completion is there, so the cancel finds nothing and the write stands; turmoil runs an operation only when it is reaped, so its cancel finds the write, completes it with ECANCELED and never runs it (crates/turmoil-io-uring/src/sim.rs:95)
  submit the write: Ok(1)
  submit the cancel: Ok(1)
- write and cancel: [5, -ENOENT]
- the file: Ok(b"hello")
+ write and cancel: [-ECANCELED, 0]
+ the file: Ok(b"")
