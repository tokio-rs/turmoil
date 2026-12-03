# no-dual-stack: Linux lets a v6 socket on the wildcard address connect to a v4 address, with v4-mapped addresses for its peer and for itself; turmoil keeps the two families apart and refuses the connect with EAFNOSUPPORT (crates/turmoil-net/src/kernel/mod.rs:544)
  the v4 socket: 127.0.0.1:<p1>
  the v6 socket: [::]:<p2>
- connect: Ok(())
- peer_addr: Ok([::ffff:127.0.0.1]:<p1>)
- local_addr: Ok([::ffff:127.0.0.1]:<p2>)
- send: Ok(5)
- the v4 socket, recv_from: Ready(Ok((b"hello", 127.0.0.1:<p2>)))
+ connect: Err(Uncategorized/EAFNOSUPPORT)
+ peer_addr: Err(NotConnected)
+ local_addr: Ok([::]:<p2>)
+ send: Err(NotConnected)
+ the v4 socket, recv_from: Pending
