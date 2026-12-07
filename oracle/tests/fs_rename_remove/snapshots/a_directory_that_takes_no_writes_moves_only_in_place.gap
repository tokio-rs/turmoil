# no-permission-checks: Linux refuses one who is not root the move of a directory to another parent when the mode of the directory itself gives no write permission, for its `..` changes, with EACCES; the shim stores the mode and never looks at it, so the directory moves (crates/turmoil-fs/src/tree.rs:995)
  to a name beside its own: Ok(())
- into another directory: Err(PermissionDenied/EACCES)
- what is left: ["other/ 755", "renamed/ 555"]
+ into another directory: Ok(())
+ what is left: ["other/ 755", "other/dir/ 555"]
