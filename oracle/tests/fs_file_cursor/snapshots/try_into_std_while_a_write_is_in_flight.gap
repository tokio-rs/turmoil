# no-operation-in-flight: tokio makes a write on a thread that shares the file until it is done, so try_into_std hands the File back while the write is in flight; the shim writes inside poll_write, and its try_into_std converts every time (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:331)
  write: Ok(())
- try_into_std succeeds: false
+ try_into_std succeeds: true
  flush: Ok(())
  try_into_std succeeds then: true
  the file: Ok(b"hello")
