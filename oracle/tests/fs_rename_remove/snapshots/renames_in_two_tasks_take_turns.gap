# no-operation-in-flight: tokio hands each rename to a thread and its task waits for it, so the second task has asked for its rename before the first asks for its second, and finds nothing to rename; the shim renames inside the first poll, so the first task runs to its end before the second starts (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:207)
  one task, a to b and then b to c: (Ok(()), Ok(()))
- the other, c to d: Err(NotFound/ENOENT)
- what is left: ["c 644 x1 b\"hello\""]
+ the other, c to d: Ok(())
+ what is left: ["d 644 x1 b\"hello\""]
