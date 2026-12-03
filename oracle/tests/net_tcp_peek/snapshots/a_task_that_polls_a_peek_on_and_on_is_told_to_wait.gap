# no-coop-budget: tokio charges poll_peek to the budget of the task that calls it and returns Pending once that is spent, having woken the task to come back; the shim's takes no part in the budget and is ready every time (crates/turmoil-net/src/shim/tokio/net/tcp/stream.rs:99)
  poll_peek: Ready(Ok(b"hello"))
- told to wait, in a thousand more: true
- woken: true
+ told to wait, in a thousand more: false
+ woken: false
  poll_peek, then: Ready(Ok(b"hello"))
