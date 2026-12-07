# late-connect-poll-is-refused: on Linux a connection that was made is there whenever its connect is polled next, though the peer wrote and left meanwhile; the connect of turmoil takes every state but Established for a failed handshake, so with the FIN of the peer in it says ConnectionRefused (crates/turmoil-net/src/kernel/tcp.rs:66)
  connect, polled once: Pending
- connect, awaited then: Ok(())
- read to the end: Ok(b"hello")
+ connect, awaited then: Err(ConnectionRefused)
