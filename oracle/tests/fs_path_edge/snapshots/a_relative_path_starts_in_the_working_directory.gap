# no-working-directory: real starts a path that is not absolute in the working directory of the process, which is the scratch directory here, so what a relative path wrote is found by the whole path; the shim has no working directory and starts every path at the root of the simulated filesystem, so the file is made at /file, outside the scratch directory (crates/turmoil-fs/src/tree.rs:686)
  write: Ok(())
- read by the whole path: Ok(b"hello")
- canonicalize: Ok("<root>/file")
+ read by the whole path: Err(NotFound/ENOENT)
+ canonicalize: Ok("/file")
  create_dir_all: Ok(())
  rename: Ok(())
- what is left: ["dir/ 755", "dir/sub/ 755", "dir/sub/moved 644 x1 b\"hello\""]
+ what is left: []
