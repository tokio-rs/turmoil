# no-dual-stack: on Linux a socket on [::] receives IPv4 too, from IPv4-mapped addresses, and what it sends to one goes over IPv4; turmoil looks for the socket of a datagram in the family of its destination alone, and takes ::ffff:127.0.0.1 for an address beyond the host, with no source address for it (crates/turmoil-net/src/kernel/udp.rs:192, crates/turmoil-net/src/kernel/udp.rs:109)
  bound: [::]:<p1>
  an ipv4 peer: 127.0.0.1:<p2>
  the peer sends: Ok(4)
- received: Ready(Ok((b"ping", [::ffff:127.0.0.1]:<p2>)))
- the answer: Ok(4)
- the peer receives: Ready(Ok((b"pong", 127.0.0.1:<p1>)))
+ received: Pending
+ the answer: Err(AddrNotAvailable)
+ the peer receives: Pending
