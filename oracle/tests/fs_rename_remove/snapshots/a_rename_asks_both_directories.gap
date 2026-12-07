# no-permission-checks: Linux refuses one who is not root a rename out of, into or within a directory whose mode gives no write permission, with EACCES; the shim stores the mode and never looks at it, so all three renames are made (crates/turmoil-fs/src/tree.rs:995)
- out of a directory that takes no writes: Err(PermissionDenied/EACCES)
- into it: Err(PermissionDenied/EACCES)
- within it: Err(PermissionDenied/EACCES)
- what is left: ["closed/ 555", "closed/out 644 x1 b\"out\"", "closed/stay 644 x1 b\"stay\"", "open/ 755", "open/in 644 x1 b\"in\""]
+ out of a directory that takes no writes: Ok(())
+ into it: Ok(())
+ within it: Ok(())
+ what is left: ["closed/ 555", "closed/in 644 x1 b\"in\"", "closed/moved 644 x1 b\"stay\"", "open/ 755", "open/out 644 x1 b\"out\""]
