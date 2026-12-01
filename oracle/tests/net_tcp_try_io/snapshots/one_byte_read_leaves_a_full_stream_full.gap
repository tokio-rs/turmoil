# silly-window: Linux keeps the window of a full receiver shut until a segment's worth is free, so a byte read leaves the sender full; turmoil answers the sender's window probe with the one byte that was freed, the sender fills it, and the one byte of room that leaves in its send buffer makes the stream writable (crates/turmoil-net/src/kernel/tcp.rs:1231)
  the peer reads a byte: Ok(())
- writable: Pending
- try_write: Err(WouldBlock)
+ writable: Ready(Ok(()))
+ try_write: Ok(b"h")
