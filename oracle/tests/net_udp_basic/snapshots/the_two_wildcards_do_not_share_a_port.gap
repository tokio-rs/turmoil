# no-dual-stack: on Linux a socket on [::] is one of IPv4 too, so it and a socket on 0.0.0.0 keep each other off a port; turmoil looks for a conflict among the bindings of one family alone and binds both (crates/turmoil-net/src/kernel/mod.rs:322)
  the wildcard of ipv6: [::]:<p1>
- that of ipv4, on its port: Err(AddrInUse)
+ that of ipv4, on its port: Ok(0.0.0.0:<p1>)
  the wildcard of ipv4: 0.0.0.0:<p2>
- that of ipv6, on its port: Err(AddrInUse)
+ that of ipv6, on its port: Ok([::]:<p2>)
