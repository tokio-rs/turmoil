# no-operation-in-flight: tokio hands each write to a thread and its task waits for it at the flush, or gives way once the budget of the task is spent, so the other writer of the join! has begun before the first is done; the shim opens, writes and flushes inside the first poll, so the first writer runs to its end before the other starts (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:478)
- the other had begun when the long one was done: Ok(true)
+ the other had begun when the long one was done: Ok(false)
  the other: Ok(())
