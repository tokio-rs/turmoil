# udp-connect-unchecked: Linux routes the peer of a UDP connect and binds a socket on the wildcard address to the source address of that route, so the socket tells that address and is reached at no other; turmoil's connect only stores the peer and leaves the wildcard binding, so local_addr still tells 0.0.0.0 and the peer still reaches the socket at 127.0.0.2 (crates/turmoil-net/src/kernel/mod.rs:553)
  before connect: Ok(0.0.0.0:<p1>)
  connect: Ok(())
- after connect: Ok(127.0.0.1:<p1>)
+ after connect: Ok(0.0.0.0:<p1>)
  the peer sends to another address: Ok(5)
- recv: Pending
+ recv: Ready(Ok(b"hello"))
