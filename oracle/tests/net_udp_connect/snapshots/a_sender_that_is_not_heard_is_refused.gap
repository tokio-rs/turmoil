# udp-no-icmp: Linux has no socket for a datagram to a connected socket from another than its peer and answers with an ICMP port unreachable, so the next send of a connected sender fails with ConnectionRefused; turmoil filters the datagram out in silence (crates/turmoil-net/src/kernel/udp.rs:317)
  send: Ok(3)
- the next send: Err(ConnectionRefused)
+ the next send: Ok(3)
