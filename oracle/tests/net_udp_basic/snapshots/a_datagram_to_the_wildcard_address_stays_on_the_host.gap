# unspecified-destination: Linux takes 0.0.0.0 as a destination for the loopback, so the datagram reaches the socket bound to the port; turmoil takes it for an address beyond the host and sends the datagram out of the link, where no host has it, or finds no source address for it on a socket at the wildcard and says AddrNotAvailable (crates/turmoil-net/src/kernel/udp.rs:98)
  the receiver: 0.0.0.0:<p1>
  a sender at an address: 127.0.0.1:<p2>
  send_to: Ok(5)
- received: Ready(Ok((b"hello", 127.0.0.1:<p2>)))
+ received: Pending
  a sender at the wildcard: 0.0.0.0:<p3>
- send_to: Ok(5)
- received: Ready(Ok((b"hello", 127.0.0.1:<p3>)))
+ send_to: Err(AddrNotAvailable)
+ received: Pending
