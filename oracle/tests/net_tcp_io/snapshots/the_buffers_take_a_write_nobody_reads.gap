# socket-buffer-size: Linux gives a connection over the loopback a send buffer of megabytes and takes the whole write at once; turmoil holds 64 KiB to send and 64 KiB received, so a writer waits for a reader beyond 128 KiB (crates/turmoil-net/src/kernel/socket.rs:21)
- write 160 KiB, with nobody reading: Ready(Ok(()))
+ write 160 KiB, with nobody reading: Pending
  what the peer reads: Ok(<163840 bytes, fnv 1b9b1f6c5eb61f5e>)
