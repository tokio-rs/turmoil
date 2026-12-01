# no-dual-stack: Linux takes a connection to an IPv4-mapped address over IPv4, to a listener of IPv4; turmoil keeps the two families apart, takes ::ffff:127.0.0.1 for an address beyond the host and says AddrNotAvailable (crates/turmoil-net/src/kernel/tcp.rs:847)
  the listener: Ok(127.0.0.1:<p1>)
- connect: Ok(())
- the client, of itself: Ok([::ffff:127.0.0.1]:<p2>)
- the client, of its peer: Ok([::ffff:127.0.0.1]:<p1>)
- the server, of itself: Ok(127.0.0.1:<p1>)
- the server, of its peer: Ok(127.0.0.1:<p2>)
- the listener, of who it accepted: 127.0.0.1:<p2>
+ connect: Err(AddrNotAvailable)
