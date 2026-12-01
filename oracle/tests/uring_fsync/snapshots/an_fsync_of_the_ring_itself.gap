# ring-fd-not-a-descriptor: the kernel finds the ring behind its number and fails the fsync with EINVAL, as it does for any descriptor that cannot be synced; turmoil looks the number up among the open files of the simulated filesystem, where a ring is not, and fails with EBADF (crates/turmoil-io-uring/src/sim.rs:297)
- fsync: -EINVAL
+ fsync: -EBADF
