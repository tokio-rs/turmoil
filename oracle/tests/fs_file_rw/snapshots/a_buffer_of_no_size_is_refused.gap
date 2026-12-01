# max-buf-size-zero: tokio panics on set_max_buf_size(0) and keeps the buffer it had; the shim takes the zero, and every read and write through the handle then moves nothing, so write_all fails with WriteZero (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:336)
- set_max_buf_size(0) panics: true
- the buffer: 2097152
- write: Ok(())
+ set_max_buf_size(0) panics: false
+ the buffer: 0
+ write: Err(WriteZero)
  flush: Ok(())
