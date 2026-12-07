# completion-queue-unbounded: the kernel's completion queue holds cq_entries completions, keeps the rest back and hands it over at the next enter that finds room; turmoil's holds any number (crates/turmoil-io-uring/src/sim.rs:132)
  submits: [Ok(2), Ok(2), Ok(2)]
- completions in the queue: 4
+ completions in the queue: 6
  a submit of nothing: Ok(0)
- completions in the queue then: 2
+ completions in the queue then: 0
  what completed: [1, 2, 3, 4, 5, 6]
