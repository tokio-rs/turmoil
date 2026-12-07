# readable-ends-at-first-poll: Tokio hears of a completion at a turn of its reactor, so a wait for a ring whose readiness was cleared gives way to the runtime, and time passes beside a task that keeps its ring busy; turmoil's readable() is over at once when a completion is due, as every one is without io_latency, so such a task never gives way, no simulated time passes and the run hangs (crates/turmoil-io-uring/src/async_fd.rs:85)
- a task that writes on and on, after a while: Pending
- the write that it left: [1]
+ !! hung
