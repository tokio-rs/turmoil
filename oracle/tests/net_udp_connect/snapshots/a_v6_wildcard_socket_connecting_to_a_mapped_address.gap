# no-dual-stack: Linux connects a v6 socket on the wildcard address to an IPv4-mapped address over IPv4, and the socket then tells a mapped address for itself as well; turmoil takes ::ffff:127.0.0.1 for an address of IPv6 beyond the host, so connect stores it as the peer and leaves the socket on [::], and send finds no source address for it and says AddrNotAvailable (crates/turmoil-net/src/kernel/mod.rs:553, crates/turmoil-net/src/kernel/udp.rs:109)
  the v4 socket: 127.0.0.1:<p1>
  the v6 socket: [::]:<p2>
  connect: Ok(())
  peer_addr: Ok([::ffff:127.0.0.1]:<p1>)
- local_addr: Ok([::ffff:127.0.0.1]:<p2>)
- send: Ok(5)
- the v4 socket, recv_from: Ready(Ok((b"hello", 127.0.0.1:<p2>)))
+ local_addr: Ok([::]:<p2>)
+ send: Err(AddrNotAvailable)
+ the v4 socket, recv_from: Pending
