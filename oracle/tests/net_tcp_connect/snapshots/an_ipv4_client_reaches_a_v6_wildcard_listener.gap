# no-dual-stack: on Linux a listener on [::] accepts the clients of IPv4 and tells their addresses as IPv4-mapped ones; turmoil looks for a listener in the family of the SYN alone and refuses the connection (crates/turmoil-net/src/kernel/tcp.rs:755)
  the listener: Ok([::]:<p1>)
- connect: Ok(())
- the client, of itself: Ok(127.0.0.1:<p2>)
- the client, of its peer: Ok(127.0.0.1:<p1>)
- the server, of itself: Ok([::ffff:127.0.0.1]:<p1>)
- the server, of its peer: Ok([::ffff:127.0.0.1]:<p2>)
- the listener, of who it accepted: [::ffff:127.0.0.1]:<p2>
+ connect: Err(ConnectionRefused)
