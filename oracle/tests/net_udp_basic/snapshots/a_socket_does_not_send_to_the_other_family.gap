# no-dual-stack: Linux takes an IPv4 destination on an IPv6 socket, and tells a socket that is bound to an IPv6 address, and so is for IPv6 alone, that the network is unreachable; turmoil keeps the two families apart and refuses with EAFNOSUPPORT (crates/turmoil-net/src/kernel/mod.rs:504)
  ipv4 to ipv6: Err(Uncategorized/EAFNOSUPPORT)
- ipv6 to ipv4: Err(NetworkUnreachable)
+ ipv6 to ipv4: Err(Uncategorized/EAFNOSUPPORT)
