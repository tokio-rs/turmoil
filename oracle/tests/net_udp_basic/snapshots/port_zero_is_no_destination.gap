# udp-port-zero: Linux refuses a datagram to port 0 with EINVAL; turmoil does not look at the port of a destination and sends the datagram, to a port that no socket can be bound to (crates/turmoil-net/src/kernel/udp.rs:136)
- send_to: Err(InvalidInput)
+ send_to: Ok(5)
