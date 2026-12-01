# no-slice-of-addresses: real takes a slice of addresses for an address, and send_to sends to the first of them alone; turmoil's ToSocketAddrs comes to one address and has no impl for a slice, so a call with one does not compile, which the case notes as false (crates/turmoil-net/src/shim/tokio/net/addr.rs:19)
- a slice is taken for an address: true
- the first of two gets: Ok(b"hello")
- the second gets: Err(WouldBlock)
- to one of IPv6 first: Err(Uncategorized/EAFNOSUPPORT)
- to none: Err(InvalidInput)
+ a slice is taken for an address: false
