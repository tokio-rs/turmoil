# deferred-write-error: tokio takes a write to a directory handle with Ok, makes it on a thread and reports its EBADF at the next flush, once; the shim writes inside poll_write and fails the write itself, so its flush has nothing to report (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:478)
- write: Ok(2)
- flush: Err(Uncategorized/EBADF)
+ write: Err(Uncategorized/EBADF)
+ flush: Ok(())
  flush again: Ok(())
  what is left: ["dir/ 755", "dir/file 644 x1 b\"0123456789\""]
