# no-slice-of-addresses: real takes a slice of addresses for an address, and lookup_host gives all of them back; turmoil's ToSocketAddrs comes to one address and has no impl for a slice, so a call with one does not compile, which the case notes as false (crates/turmoil-net/src/shim/tokio/net/addr.rs:19)
- a slice is taken for an address: true
- three, the last as the first: Ok([127.0.0.1:<p1>, [::1]:<p1>, 127.0.0.1:<p1>])
- none: Ok([])
+ a slice is taken for an address: false
