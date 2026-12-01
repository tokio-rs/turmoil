# no-operation-in-flight: tokio reads on a thread, so a read dropped at its first poll has taken nothing, what the thread read stays in the file's buffer for the reads that follow, and a seek counts from the last byte that one of them took; the shim reads inside poll_read, so the dropped read is Ready and has moved the cursor past its eight bytes (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:466)
- a read of eight bytes, polled once: Pending
- read two bytes: Ok(b"01")
- seek by nothing: Ok(2)
- read on: Ok(b"23456789")
+ a read of eight bytes, polled once: Ready(Ok(8))
+ read two bytes: Ok(b"89")
+ seek by nothing: Ok(10)
+ read on: Ok(b"")
