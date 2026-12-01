# reset-discards-received: real keeps the bytes that arrived before a reset and reads them before it reports the reset, where turmoil empties the receive buffer when the reset arrives, and has a read report the reset ahead of whatever is in that buffer (crates/turmoil-net/src/kernel/tcp.rs:743 and :894)
- read: Ok(b"reply")
+ read: Err(ConnectionReset)
  read again: Err(ConnectionReset)
