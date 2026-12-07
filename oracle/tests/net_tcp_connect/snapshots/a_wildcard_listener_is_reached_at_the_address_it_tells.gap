# unspecified-destination: Linux takes 0.0.0.0 as a destination for the loopback, so a listener on the wildcard address is reached at the address it tells; turmoil takes 0.0.0.0 for an address beyond the host, finds no source address for it and says AddrNotAvailable (crates/turmoil-net/src/kernel/tcp.rs:847)
  the listener: Ok(0.0.0.0:<p1>)
- connect: Ok(())
- the client, of itself: Ok(127.0.0.1:<p2>)
- the client, of its peer: Ok(127.0.0.1:<p1>)
- the server, of itself: Ok(127.0.0.1:<p1>)
- the server, of its peer: Ok(127.0.0.1:<p2>)
- the listener, of who it accepted: 127.0.0.1:<p2>
+ connect: Err(AddrNotAvailable)
