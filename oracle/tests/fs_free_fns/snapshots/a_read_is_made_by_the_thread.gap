# no-operation-in-flight: tokio hands a read to a thread, which reads when it gets to it, so a read that waits for the thread returns what is written to the file meanwhile; the shim reads inside the first poll, so it returns what the file held then (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:100)
  write while the read waits: Ok(())
- read: Ok(b"after")
+ read: Ok(b"before")
