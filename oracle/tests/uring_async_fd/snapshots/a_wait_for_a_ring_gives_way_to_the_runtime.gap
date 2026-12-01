# readable-ends-at-first-poll: Tokio hears of a completion at a turn of its reactor, so a wait for a ring that it holds no readiness for is not over at its first poll, and a task that drains and clears its ring gives way at every round; turmoil's readable() is over at once when a completion is due, as every one is without io_latency, so one poll gets through all three rounds (crates/turmoil-io-uring/src/async_fd.rs:85)
- three rounds of a write, polled once: Pending
+ three rounds of a write, polled once: Ready([1, 1, 1])
  the writes, in the end: [1, 1, 1]
