# submit-never-short: the kernel stops a submit at an entry it cannot prepare (a write that asks for a buffer of the kernel's choosing), fails that entry and leaves what is behind it queued; turmoil answers such an entry and goes on to submit the whole queue (crates/turmoil-io-uring/src/submit.rs:81)
- submit, with three queued: Ok(2)
- entries queued: 1
- what completed: [1, 2]
- submit again: Ok(1)
- what completed then: [3]
+ submit, with three queued: Ok(3)
+ entries queued: 0
+ what completed: [1, 2, 3]
+ submit again: Ok(0)
+ what completed then: []
