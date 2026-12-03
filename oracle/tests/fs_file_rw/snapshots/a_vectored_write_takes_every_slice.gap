# no-vectored-write: tokio's File overrides poll_write_vectored and is_write_vectored, so one call takes every slice up to max_buf_size; the shim overrides neither, so the default of AsyncWrite writes the first slice alone and is_write_vectored is false (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:471)
- is_write_vectored: true
- write_vectored: Ok(5)
- with a buffer of four: Ok(4)
+ is_write_vectored: false
+ write_vectored: Ok(2)
+ with a buffer of four: Ok(2)
  flush: Ok(())
- the file: Ok(b"abcdeabcd")
+ the file: Ok(b"abab")
