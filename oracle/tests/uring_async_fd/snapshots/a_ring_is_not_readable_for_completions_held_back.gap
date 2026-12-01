# completion-queue-unbounded: the kernel's completion queue holds cq_entries completions and keeps the rest back until the ring is entered again, so a ring is not readable for what is held back until a submit brings it over; turmoil's holds any number, so the first turn takes all three and no submit makes the ring readable again (crates/turmoil-io-uring/src/sim.rs:132)
  room for completions: 2
  three submits of an entry that fails: [Ok(1), Ok(1), Ok(1)]
- a turn: [-EBADF, -EBADF]
+ a turn: [-EBADF, -EBADF, -EBADF]
  readable, with a completion held back: Pending
  a submit of nothing: Ok(0)
- readable then: Ready(Ok(()))
- the completion: [-EBADF]
+ readable then: Pending
+ the completion: []
