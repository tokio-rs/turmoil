# no-operation-in-flight: tokio reads a listing on a thread, thirty-two entries at a time, so with the thread busy a listing of forty has thirty-two entries and its poll_next_entry is Pending for the rest; the shim takes every entry when the listing is asked for, and its poll_next_entry is Ready every time (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:130)
- entries of forty with the thread busy: 32
- entries once it is free: 8
+ entries of forty with the thread busy: 40
+ entries once it is free: 0
