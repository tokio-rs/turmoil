# fd-resolved-at-reap: the kernel has run the fsync by the time submit_and_wait(1) returns, so that closing the descriptor afterwards cannot change what it came to; turmoil runs the fsync when its completion is reaped and looks the number up only then, so an fsync that was done fails with EBADF (crates/turmoil-io-uring/src/sim.rs:297)
  submit and wait for it: Ok(1)
- fsync: 0
+ fsync: -EBADF
