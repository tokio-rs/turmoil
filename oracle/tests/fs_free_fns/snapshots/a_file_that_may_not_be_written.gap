# no-permission-checks: Linux refuses one who is not root an open to write that the mode of the file denies, with EACCES, so write and a copy onto the file fail and leave it as it was, and so does a copy onto its copy, which is read-only as well; the shim stores the mode and never looks at it, so both overwrite the file, the copy onto it leaves it with the mode of its source, and the copy then made from it is no longer read-only (crates/turmoil-fs/src/tree.rs:1158)
- write: Err(PermissionDenied/EACCES)
- copy onto it: Err(PermissionDenied/EACCES)
+ write: Ok(())
+ copy onto it: Ok(5)
  copy from it: Ok(5)
- copy onto its copy: Err(PermissionDenied/EACCES)
- what is left: ["copy 444 x1 b\"hello\"", "file 444 x1 b\"hello\"", "other 644 x1 b\"other\""]
+ copy onto its copy: Ok(5)
+ what is left: ["copy 644 x1 b\"other\"", "file 644 x1 b\"other\"", "other 644 x1 b\"other\""]
