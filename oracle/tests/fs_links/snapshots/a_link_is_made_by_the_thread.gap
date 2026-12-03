# no-operation-in-flight: tokio hands symlink and hard_link to a thread, so while that thread is busy each is Pending and no link is there; the shim makes the link inside the first poll, which is Ready with the link there (crates/turmoil-fs/src/shim/tokio/fs/mod.rs:216)
- symlink, polled once: Pending
- hard_link, polled once: Pending
- the symbolic link is there: Ok(false)
- the hard link is there: Ok(false)
+ symlink, polled once: Ready(Ok(()))
+ hard_link, polled once: Ready(Ok(()))
+ the symbolic link is there: Ok(true)
+ the hard link is there: Ok(true)
  what is left: ["file 644 x2 b\"hello\"", "hard 644 x2 b\"hello\"", "soft -> file"]
