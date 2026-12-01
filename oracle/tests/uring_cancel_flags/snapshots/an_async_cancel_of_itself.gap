# async-is-a-no-op: real runs a cancel with ASYNC on a worker, where it is under way itself while it looks through the ring, so it finds itself and fails with EALREADY; turmoil takes ASYNC for nothing and runs the cancel as it is submitted, where it finds nothing (crates/turmoil-io-uring/src/submit.rs:94)
- cancel: -EALREADY
+ cancel: -ENOENT
