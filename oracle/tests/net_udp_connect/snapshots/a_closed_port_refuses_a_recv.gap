# udp-no-icmp: Linux answers a datagram to a closed port with an ICMP port unreachable, which a recv of the connected socket reports as ConnectionRefused; turmoil drops the datagram in silence, so the recv waits on (crates/turmoil-net/src/kernel/udp.rs:235)
  send: Ok(5)
- recv: Ready(Err(ConnectionRefused))
+ recv: Pending
  recv again: Pending
