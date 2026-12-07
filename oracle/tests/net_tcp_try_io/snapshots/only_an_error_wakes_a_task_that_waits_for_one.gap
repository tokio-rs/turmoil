# error-wait-woken-by-reads: tokio wakes a task in ready only for an event that its interest takes in, so bytes leave one that waits for an error asleep; turmoil keeps that task on the wait list of the read direction, and wakes all of the list for anything to read (crates/turmoil-net/src/shim/tokio/net/tcp/stream.rs:179)
  at first: Pending
- woken by bytes: false
+ woken by bytes: true
  after the bytes: Pending
  woken by a reset: true
  after the reset: Ready(Ok(ERROR))
