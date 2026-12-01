# half-peek-own-waker: Tokio's peek of a read half is a poll_peek, so it waits in the one waker slot of the poll_* methods and loses it to the next task that polls; the shim's is the peek of the stream, which waits on a waker of its own, so the bytes wake both tasks (crates/turmoil-net/src/shim/tokio/net/tcp/split_owned.rs:87, crates/turmoil-net/src/shim/tokio/net/tcp/split.rs:54)
  the half peeks: Pending
  another task polls the stream: Pending
- the half is woken: false
+ the half is woken: true
  the other task is woken: true
