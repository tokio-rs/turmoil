# no-operation-in-flight: tokio hands an open to a thread, so while that thread is busy the open is Pending and has made no file; the shim opens inside the first poll, which is Ready with the file there (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:305)
- create, polled once: Pending
- the file is there: Ok(false)
+ create, polled once: Ready(Ok(()))
+ the file is there: Ok(true)
  what is left once the thread is free: ["file 644 x1 b\"\""]
