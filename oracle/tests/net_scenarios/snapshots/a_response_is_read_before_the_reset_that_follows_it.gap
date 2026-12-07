# reset-discards-received: Linux keeps the bytes that arrived before a reset, so the client reads the response and then the error; turmoil empties the receive buffer when the reset arrives, and has a read report the reset ahead of whatever is in that buffer, so the client reads the error alone (crates/turmoil-net/src/kernel/tcp.rs:743 and :894)
  reading the response: Err(ConnectionReset)
- what was read of it: b"too long"
+ what was read of it: b""
