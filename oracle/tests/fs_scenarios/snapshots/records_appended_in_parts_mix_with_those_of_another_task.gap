# no-operation-in-flight: tokio hands each part of a record to a thread and its task waits for it before it writes the next, or gives way once the budget of the task is spent, so the parts of two records appended at once mix in the log; the shim writes inside poll_write, so a task appends all the parts of its record in one poll and each record stays in one piece (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:478)
  append two records at once: (Ok(()), Ok(()))
  the length of the log: 3200
- each record is there in one piece: false
+ each record is there in one piece: true
