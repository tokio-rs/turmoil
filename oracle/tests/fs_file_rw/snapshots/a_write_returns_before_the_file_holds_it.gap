# no-operation-in-flight: tokio hands a write to a thread and returns, so while that thread is busy the file is still empty and the flush, which waits for the write, is Pending; the shim writes inside poll_write, so the file holds the bytes when the write returns and its flush has nothing to wait for (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:478)
  write: Ok(())
- the file, with the thread busy: Ok(b"")
- flush, with the thread busy: Pending
+ the file, with the thread busy: Ok(b"hello")
+ flush, with the thread busy: Ready(Ok(()))
  flush: Ok(())
  the file then: Ok(b"hello")
