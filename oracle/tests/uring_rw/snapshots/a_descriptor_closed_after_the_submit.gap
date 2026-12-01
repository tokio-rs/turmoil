# fd-resolved-at-reap: real takes hold of the file when the write is submitted, so closing the descriptor afterwards does not stop it, where turmoil looks the descriptor up when the completion is reaped and fails the write with EBADF (crates/turmoil-io-uring/src/sim.rs:260)
- the write, reaped with its descriptor closed: [2]
- the file: Ok(b"ab23456789")
+ the write, reaped with its descriptor closed: [-EBADF]
+ the file: Ok(b"0123456789")
