# completions-shuffled: the kernel's completion queue is first in, first out, so what completed before the next entry was submitted is taken before it; turmoil shuffles all that completed since a completion was last taken, in an order of its seed (crates/turmoil-io-uring/src/sim.rs:149)
- taken, in turn: [1, 2, 3, 4]
+ !! unstable
