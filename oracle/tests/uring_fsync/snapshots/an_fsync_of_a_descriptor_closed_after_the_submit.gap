# fd-resolved-at-reap: the kernel takes hold of the open file when the entry is submitted, so that closing the descriptor afterwards changes nothing; turmoil runs the fsync when its completion is reaped and looks the number up only then, so it fails with EBADF (crates/turmoil-io-uring/src/sim.rs:297)
  submit: Ok(1)
- fsync: 0
+ fsync: -EBADF
