# peer-addr-outlives-connection: real peer_addr() is NotConnected once a connection is over, here because it was reset, where turmoil never clears the peer of a socket and goes on telling it (crates/turmoil-net/src/kernel/mod.rs:478)
  of itself: Ok(127.0.0.1:<p1>)
- of its peer: Err(NotConnected)
+ of its peer: Ok(127.0.0.1:<p2>)
