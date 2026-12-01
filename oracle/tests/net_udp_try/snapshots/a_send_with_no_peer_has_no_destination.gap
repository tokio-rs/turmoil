# udp-send-unconnected: Linux fails a send on a socket that is not connected with EDESTADDRREQ, a number that std has no kind for; turmoil fails it with the kind NotConnected (crates/turmoil-net/src/kernel/mod.rs:619)
- try_send: Err(Uncategorized/EDESTADDRREQ)
+ try_send: Err(NotConnected)
