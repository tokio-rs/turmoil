# no-slice-of-addresses: real takes a slice of addresses for an address, and a connect tries each in turn until one takes it; turmoil's ToSocketAddrs comes to one address and has no impl for a slice, so a call with one does not compile, which the case notes as false (crates/turmoil-net/src/shim/tokio/net/addr.rs:19)
- a slice is taken for an address: true
- a stream, past one that refuses: Ok(127.0.0.1:<p1>)
- a stream, refused, then no route: Err(NetworkUnreachable)
- a stream, no route, then refused: Err(ConnectionRefused)
- a stream, with none: Err(InvalidInput)
- a UDP socket, past one of IPv6: Ok(127.0.0.1:<p1>)
- a UDP socket, with none: Err(InvalidInput)
+ a slice is taken for an address: false
