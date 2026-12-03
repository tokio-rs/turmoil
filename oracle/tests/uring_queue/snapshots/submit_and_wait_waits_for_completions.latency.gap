# submit-never-waits: the kernel returns from submit_and_wait(n) once n completions are in the queue; turmoil's returns as soon as it has submitted, and with io_latency none is there by then (crates/turmoil-io-uring/src/submit.rs:47)
  submit and wait for three: Ok(3)
- completions in the queue: 3
+ completions in the queue: 0
  wait for three again: Ok(0)
  user_data, result, flags: [(1, 0, 0), (2, 0, 0), (3, 0, 0)]
