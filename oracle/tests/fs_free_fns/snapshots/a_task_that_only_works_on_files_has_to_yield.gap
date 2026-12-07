# no-coop-budget: tokio hands every read to a thread and charges one that is done at once to the budget of its task, so a task has to yield before it is through a thousand of them, however fast the thread is; the shim reads inside the poll, waits for nothing while the disk has no latency and takes no part in the budget, so one poll gets through them all (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:42)
- a thousand reads, polled once: Pending
+ a thousand reads, polled once: Ready(Ok(()))
  the reads, in the end: Ok(())
