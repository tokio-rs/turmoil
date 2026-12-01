# unspecified-destination: Linux takes 0.0.0.0 as a destination for the loopback, so the peer of the connect is 127.0.0.1 and the datagram arrives; turmoil keeps 0.0.0.0 as the peer, takes it for an address beyond the host and sends the datagram out of the link, where no host has it (crates/turmoil-net/src/kernel/udp.rs:98)
  the socket there: 127.0.0.1:<p1>
  connect: Ok(())
- peer_addr: Ok(127.0.0.1:<p1>)
+ peer_addr: Ok(0.0.0.0:<p1>)
  send: Ok(5)
- the socket there, recv: Ready(Ok(b"hello"))
+ the socket there, recv: Pending
