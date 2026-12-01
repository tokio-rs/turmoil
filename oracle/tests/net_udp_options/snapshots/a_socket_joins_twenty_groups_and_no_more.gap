# membership-limit: Linux lets a socket be in igmp_max_memberships groups, 20 by default, and refuses the next with ENOBUFS; turmoil has no limit (crates/turmoil-net/src/kernel/socket.rs:562)
  twenty groups are joined: true
- one more: Err(Uncategorized/ENOBUFS)
+ one more: Ok(())
