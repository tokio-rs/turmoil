# silly-window: Linux keeps the window of a full receiver shut until a segment's worth is free, so a byte read lets nothing more through; turmoil answers the sender's window probe with the one byte that was freed, the sender fills it and wakes its writer for that byte (crates/turmoil-net/src/kernel/tcp.rs:1231)
  the peer reads a byte: Ok(1)
- a write of a byte: Pending
+ a write of a byte: Ready(Ok(()))
