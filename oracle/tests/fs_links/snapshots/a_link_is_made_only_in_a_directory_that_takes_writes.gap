# no-permission-checks: Linux refuses one who is not root a symlink or a hard link in a directory whose mode gives no write permission, with EACCES; the shim stores the mode and never looks at it, so both links are made (crates/turmoil-fs/src/tree.rs:1085)
- symlink in it: Err(PermissionDenied/EACCES)
- hard_link into it: Err(PermissionDenied/EACCES)
+ symlink in it: Ok(())
+ hard_link into it: Ok(())
  hard_link out of it: Ok(())
- what is left: ["closed/ 755", "closed/inside 644 x2 b\"inside\"", "file 644 x1 b\"hello\"", "out 644 x2 b\"inside\""]
+ what is left: ["closed/ 755", "closed/inside 644 x2 b\"inside\"", "closed/link -> target", "closed/twin 644 x2 b\"hello\"", "file 644 x2 b\"hello\"", "out 644 x2 b\"inside\""]
