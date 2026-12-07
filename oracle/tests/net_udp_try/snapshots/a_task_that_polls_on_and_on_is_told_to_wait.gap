# no-coop-budget: tokio charges poll_send_ready to the budget of the task that calls it and returns Pending once that is spent, so a task that polls on and on has to yield though the socket is ready; turmoil's takes no part in the budget and is ready every time (crates/turmoil-net/src/shim/tokio/net/udp.rs:165)
  poll_send_ready: Ready(Ok(()))
- told to wait, in a thousand more: true
- woken: true
+ told to wait, in a thousand more: false
+ woken: false
  poll_send_ready, then: Ready(Ok(()))
