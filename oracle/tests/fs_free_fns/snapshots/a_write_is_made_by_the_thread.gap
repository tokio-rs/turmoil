# no-operation-in-flight: tokio hands a write to a thread, so while that thread is busy the write is Pending and has made no file; the shim writes inside the first poll, which is Ready with the file there (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:233)
- write, polled once: Pending
- the file is there: Ok(false)
+ write, polled once: Ready(Ok(()))
+ the file is there: Ok(true)
  read once the thread is free: Ok(b"hello")
