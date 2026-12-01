# no-coop-budget: tokio charges a peek that is ready to the budget of its task and returns Pending once that is spent, so a task that peeks on and on has to yield; the shim's peek takes no part in the budget and is ready every time (crates/turmoil-net/src/shim/tokio/net/tcp/stream.rs:87)
- a thousand peeks, polled once: Pending
+ a thousand peeks, polled once: Ready(Ok(()))
  the peeks, in the end: Ok(())
