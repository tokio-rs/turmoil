# setgid-not-inherited: Linux gives a directory made in one with the set-group-ID bit that bit too, whatever mode it is made with; the shim makes a directory with what the umask leaves of the permissions and the sticky bit of its mode, and never looks at the directory it is made in (crates/turmoil-fs/src/tree.rs:948)
  chmod 2755: Ok(())
  create_dir in it: Ok(())
  with mode 700, two deep: Ok(())
- what is left: ["dir/ 2755", "dir/a/ 2755", "dir/b/ 2700", "dir/b/c/ 2700", "dir/file 644 x1 b\"\""]
+ what is left: ["dir/ 2755", "dir/a/ 755", "dir/b/ 700", "dir/b/c/ 700", "dir/file 644 x1 b\"\""]
