# reset-discards-unsent: Linux has sent the response and the FIN of the shutdown by the time the close on an unread request sends its reset, so the client reads both and no error; turmoil sends nothing before its next tick and removes a socket closed on unread bytes at once, with all it had yet to send, so the client sees the reset alone (crates/turmoil-net/src/kernel/tcp.rs:556)
- reading the response: Ok(8)
- what was read of it: b"too long"
+ reading the response: Err(ConnectionReset)
+ what was read of it: b""
