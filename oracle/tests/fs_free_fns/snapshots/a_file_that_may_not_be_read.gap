# no-permission-checks: Linux refuses one who is not root an open to read that the mode of the file denies, with EACCES, so read, read_to_string and a copy from the file fail; the shim stores the mode and never looks at it, so all three succeed and the copy is made (crates/turmoil-fs/src/tree.rs:1158)
- read: Err(PermissionDenied/EACCES)
- read_to_string: Err(PermissionDenied/EACCES)
- copy from it: Err(PermissionDenied/EACCES)
+ read: Ok(b"hello")
+ read_to_string: Ok("hello")
+ copy from it: Ok(5)
  write: Ok(())
- what is left: ["file 644 x1 b\"written\""]
+ what is left: ["copy 200 x1 b\"hello\"", "file 644 x1 b\"written\""]
