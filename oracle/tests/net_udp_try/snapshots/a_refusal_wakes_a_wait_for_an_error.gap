# udp-no-icmp: Linux answers a datagram to a closed port with an ICMP port unreachable, which wakes who waits for an error on the connected socket (tokio reads it as WRITE_CLOSED too) and is the ConnectionRefused of its next send; turmoil drops the datagram in silence, so no error is ever ready and the send goes out (crates/turmoil-net/src/kernel/udp.rs:235)
  a wait for an error: Pending
  try_send: Ok(5)
- woken: true
- the wait: Ready(Ok(ERROR))
- ready to write: Ok(WRITABLE | WRITE_CLOSED)
+ woken: false
+ the wait: Pending
+ ready to write: Ok(WRITABLE)
  try_recv: Err(WouldBlock)
- try_send again: Err(ConnectionRefused)
+ try_send again: Ok(5)
