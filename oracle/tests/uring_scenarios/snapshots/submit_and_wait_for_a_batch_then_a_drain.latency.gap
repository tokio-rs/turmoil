# submit-never-waits: the kernel returns from submit_and_wait(8) once eight completions are in the queue; turmoil's returns as soon as it has submitted, and with io_latency none is there by then (crates/turmoil-io-uring/src/submit.rs:47)
  submit_and_wait for eight: Ok(8)
- the completions that are there: [1000, 1000, 1000, 1000, 1000, 1000, 1000, 1000]
+ the completions that are there: []
  the file is the data: Ok(true)
