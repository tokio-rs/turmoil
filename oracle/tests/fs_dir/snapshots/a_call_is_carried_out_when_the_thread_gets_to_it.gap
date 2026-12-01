# no-operation-in-flight: tokio hands the work of a call to a thread, so a call polled while the thread is busy is Pending and has made and removed nothing until the thread gets to it; the shim does the work inside the first poll, which is Ready with the directory made or removed (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:79)
- to make one and to remove one, polled once: (Pending, Pending)
- the one to make is there: Ok(false)
- the one to remove is there: Ok(true)
+ to make one and to remove one, polled once: (Ready(Ok(())), Ready(Ok(())))
+ the one to make is there: Ok(true)
+ the one to remove is there: Ok(false)
  what is left: ["new/ 755", "new/sub/ 755"]
