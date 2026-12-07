# no-operation-in-flight: tokio hands a removal to a thread, so while that thread is busy the removal is Pending and the name is still there; the shim removes inside the first poll, which is Ready with the name gone (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:202)
- a removal, polled once: Pending
- the name is there: Ok(true)
+ a removal, polled once: Ready(Ok(()))
+ the name is there: Ok(false)
  what is left: []
