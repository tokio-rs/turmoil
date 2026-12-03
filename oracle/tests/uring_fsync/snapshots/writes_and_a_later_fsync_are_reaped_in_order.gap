# completions-shuffled: the kernel posts a completion when its operation is done and the ring hands completions out in the order they were posted; turmoil shuffles all the completions that are due when one is reaped, whenever each became due, so an fsync is reaped ahead of writes that were done before it was submitted and the order varies with the seed (crates/turmoil-io-uring/src/sim.rs:149)
- the completions, in order: [1, 2, 3]
+ !! unstable
