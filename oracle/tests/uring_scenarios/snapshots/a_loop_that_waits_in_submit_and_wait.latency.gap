# submit-never-waits: the kernel returns from submit_and_wait(1) once a completion is in the queue; turmoil's returns as soon as it has submitted, and with io_latency no completion is due until simulated time passes, which it never does for a loop that goes round without an await (crates/turmoil-io-uring/src/submit.rs:47)
  entries in the queue: 8
- what the loop submitted: 8
- the writes: [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000]
- the file is the data: Ok(true)
+ !! hung
