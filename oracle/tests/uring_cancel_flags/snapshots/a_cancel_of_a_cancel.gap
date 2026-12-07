# cancel-finds-unreaped: real has completed the first cancel by the time it looks at the second, which finds nothing; turmoil's cancel also looks through the completions that wait to be reaped, finds that of the first cancel and turns its ENOENT into ECANCELED (crates/turmoil-io-uring/src/sim.rs:95)
- cancels: [-ENOENT, -ENOENT]
+ cancels: [-ECANCELED, 0]
