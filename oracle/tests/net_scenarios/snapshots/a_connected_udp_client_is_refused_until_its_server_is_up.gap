# udp-no-icmp: Linux answers a datagram to a port that nobody has with an ICMP port unreachable, which the recv of the connected socket reports as ConnectionRefused; turmoil drops the datagram in silence, so the recv waits until the client gives up on it (crates/turmoil-net/src/kernel/udp.rs:235)
  connect: Ok(())
  send: Ok(4)
- before the server is up: Ready(Err(ConnectionRefused))
+ before the server is up: Pending
  send again: Ok(4)
  once it is: Ok(b"pong")
  the server: Ok(4)
