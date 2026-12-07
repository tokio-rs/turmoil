# no-slice-of-addresses: real takes a slice of addresses for an address, and a bind takes the first of them that it can; turmoil's ToSocketAddrs comes to one address and has no impl for a slice, so a call with one does not compile, which the case notes as false (crates/turmoil-net/src/shim/tokio/net/addr.rs:19)
- a slice is taken for an address: true
- a listener, the third free: Ok(::1)
- a listener, ::1 and 127.0.0.1 free: Ok(::1)
- a listener, the last in use: Err(AddrInUse)
- a listener, with none: Err(InvalidInput)
- a UDP socket, the last free: Ok(127.0.0.1)
- a UDP socket, with none: Err(InvalidInput)
+ a slice is taken for an address: false
