# late-connect-poll-is-refused: on Linux a connection that was made and then reset tells its connect, polled next, of the reset; the connect of turmoil takes every state but Established for a failed handshake, and any failure but a time out for a refusal, so it says ConnectionRefused (crates/turmoil-net/src/kernel/tcp.rs:66)
  connect, polled once: Pending
- connect, awaited then: Err(ConnectionReset)
+ connect, awaited then: Err(ConnectionRefused)
