# udp-ready-before-first-poll: tokio does not know a socket that it bound to be writable until its runtime has polled for events once (1.54 assumes as much only of a stream it accepted and of a socket pair), so on a new UDP socket try_send_to would block and poll_send_ready waits to be woken; turmoil keeps no readiness to write for a UDP socket, which its kernel calls writable at all times, and so sends and tells that it is ready from the start (crates/turmoil-net/src/shim/tokio/net/udp.rs:119, crates/turmoil-net/src/kernel/mod.rs:683)
- try_send_to: Err(WouldBlock)
- poll_send_ready: Pending
- woken: true
+ try_send_to: Ok(5)
+ poll_send_ready: Ready(Ok(()))
+ woken: false
  poll_send_ready, then: Ready(Ok(()))
  try_send_to, then: Ok(5)
