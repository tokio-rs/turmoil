# no-operation-in-flight: tokio hands each removal to a thread and its task waits for it, so the second task has asked for its removal before the first asks for its second, which then finds the file gone; the shim removes inside the first poll, so the first task runs to its end before the second starts (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:202)
- one task, a and then b: (Ok(()), Err(NotFound/ENOENT))
- the other, b: Ok(())
+ one task, a and then b: (Ok(()), Ok(()))
+ the other, b: Err(NotFound/ENOENT)
  what is left: []
