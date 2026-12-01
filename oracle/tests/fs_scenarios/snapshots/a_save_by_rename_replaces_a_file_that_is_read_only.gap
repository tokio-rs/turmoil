# no-permission-checks: Linux refuses one who is not root an open to write that the mode of the file denies, with EACCES, so a file that is read-only is replaced by a rename over it and not by a write in place; the shim stores the mode and never looks at it, so the write in place succeeds and the file holds the new bytes before the save (crates/turmoil-fs/src/tree.rs:1158)
- write in place: Err(PermissionDenied/EACCES)
- the file: Ok("the old settings")
+ write in place: Ok(())
+ the file: Ok("the new settings")
  save: Ok(())
  what is left: ["settings 644 x1 b\"the new settings\""]
