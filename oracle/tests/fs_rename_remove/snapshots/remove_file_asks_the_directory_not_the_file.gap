# no-permission-checks: Linux refuses one who is not root the removal of a file from a directory whose mode gives no write permission, with EACCES; the shim stores the mode and never looks at it, so the file is removed (crates/turmoil-fs/src/tree.rs:980)
  a file that takes no writes: Ok(())
- a file in a directory that takes none: Err(PermissionDenied/EACCES)
- what is left: ["closed/ 555", "closed/file 644 x1 b\"file\"", "open/ 755"]
+ a file in a directory that takes none: Ok(())
+ what is left: ["closed/ 555", "open/ 755"]
