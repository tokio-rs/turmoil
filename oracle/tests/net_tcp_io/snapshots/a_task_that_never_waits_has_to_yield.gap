# no-coop-budget: Tokio charges every socket operation to the budget of its task and returns Pending once that is spent, so a task that never has to wait still yields; the shim's reads and writes take no part in the budget and never yield (crates/turmoil-net/src/shim/tokio/net/tcp/stream.rs:329)
- a thousand writes of a byte, polled once: Pending
+ a thousand writes of a byte, polled once: Ready(Ok(()))
  the writes, in the end: Ok(())
