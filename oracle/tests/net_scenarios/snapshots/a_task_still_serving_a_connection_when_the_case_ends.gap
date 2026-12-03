# lo-drops-net-before-runtime: Tokio drops a task that is still running with its runtime, and the sockets of the task close; fixture::lo uninstalls its Net before its runtime goes, so each socket of such a task panics as it closes, and the second panic in the drop of one task aborts the process (crates/turmoil-net/src/fixture/mod.rs:87)
  echo: Ok(b"ping")
+ !! aborted
