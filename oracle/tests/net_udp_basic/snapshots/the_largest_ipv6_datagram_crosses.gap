# udp-max-datagram: Linux limits a datagram by the 65535 bytes that an IPv6 packet can tell the length of, which leave 65527 for the payload, and sends what the MTU does not take in fragments; turmoil has no fragments and limits a datagram by the MTU of the loopback, which leaves 65488 over IPv6 (crates/turmoil-net/src/kernel/udp.rs:355)
  the sender: [::1]:<p1>
  the largest: <65527 bytes, fnv b494421829257fdc>
- send_to: Ok(65527)
- received: Ready(Ok((<65527 bytes, fnv b494421829257fdc>, [::1]:<p1>)))
+ send_to: Err(Uncategorized/EMSGSIZE)
+ received: Pending
  one byte more: Err(Uncategorized/EMSGSIZE)
  received: Pending
