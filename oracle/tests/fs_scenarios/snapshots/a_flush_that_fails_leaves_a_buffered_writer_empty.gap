# deferred-write-error: tokio takes the bytes that a buffered writer flushes with Ok and reports their failure at the flush of the file, so the writer is rid of them and its next flush has nothing to write or to report; the shim writes inside poll_write, which fails itself, so the writer keeps the bytes and every flush after it fails the same way (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:478)
  write: Ok(())
  flush: Err(Uncategorized/EBADF)
- what the writer still holds: b""
- flush again: Ok(())
+ what the writer still holds: b"hello"
+ flush again: Err(Uncategorized/EBADF)
  the file: Ok(b"as it was")
