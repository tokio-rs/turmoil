# fd-resolved-at-reap: the kernel takes hold of the file when a write is submitted, so closing the descriptor afterwards does not stop it; turmoil looks the descriptor up when the completion is reaped, finds it closed and fails every write with EBADF (crates/turmoil-io-uring/src/sim.rs:260)
  submitted, a write for each file: 3
- the writes, with their files closed: [3, 3, 5]
- the files: [Ok(b"one"), Ok(b"two"), Ok(b"three")]
+ the writes, with their files closed: [-EBADF, -EBADF, -EBADF]
+ the files: [Ok(b""), Ok(b""), Ok(b"")]
