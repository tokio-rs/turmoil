# submit-never-waits: the kernel waits out the timeout of submit_with_args for the completions it was asked for, and fails with ETIME when none came; turmoil's returns as soon as it has submitted, whatever it was asked to wait for (crates/turmoil-io-uring/src/submit.rs:69)
- a wait for one completion: Err(Uncategorized/ETIME)
+ a wait for one completion: Ok(0)
