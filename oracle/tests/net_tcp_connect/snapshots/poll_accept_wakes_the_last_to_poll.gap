# poll-accept-wakes-every-task: Tokio keeps one waker for poll_accept, that of the task that polled last; turmoil keeps the waker of every task that polled and wakes them all (crates/turmoil-net/src/kernel/mod.rs:597)
  the first waits: true
  the last waits: true
- the first is woken: false
+ the first is woken: true
  the last is woken: true
