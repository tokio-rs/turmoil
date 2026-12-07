# packets-wait-for-a-tick: Linux settles who hears a datagram to a group in the send itself, by the memberships of that moment; turmoil queues the datagram until the next tick of the fixture and looks the memberships up when it delivers it then, so a socket that joined after the send hears it and one that left after the send does not (crates/turmoil-net/src/kernel/udp.rs:211, run from crates/turmoil-net/src/fixture/mod.rs:81)
- sent just before it joined: Pending
- sent just before it left: Ready(Ok((b"hello", 127.0.0.1:<p1>)))
+ sent just before it joined: Ready(Ok((b"early", 127.0.0.1:<p1>)))
+ sent just before it left: Pending
