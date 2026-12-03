# no-operation-in-flight: tokio hands a rename to a thread, so while that thread is busy the rename is Pending and has moved nothing; the shim renames inside the first poll, which is Ready with the new name there (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:207)
- a rename, polled once: Pending
- the new name is there: Ok(false)
+ a rename, polled once: Ready(Ok(()))
+ the new name is there: Ok(true)
  what is left: ["to 644 x1 b\"hello\""]
