# cancel-finds-unreaped: real has failed the write by the time it looks at the cancel, which finds nothing; turmoil keeps the write to run when it is reaped, so its cancel finds it and completes it with ECANCELED (crates/turmoil-io-uring/src/sim.rs:95)
- write and cancel: [-EBADF, -ENOENT]
+ write and cancel: [-ECANCELED, 0]
