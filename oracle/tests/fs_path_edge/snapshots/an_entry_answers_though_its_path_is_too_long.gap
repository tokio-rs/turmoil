# dir-entry-found-by-path: std on glibc asks an entry through the directory it holds open, and tokio keeps the type the listing gave it, so an entry tells its metadata and its type though its own path is too long to use; the shim looks both up by the path the directory was listed by with the name joined to it, which it refuses as too long (crates/turmoil-fs/src/shim/std/fs/mod.rs:411)
  the name: "file"
  the path is too long: true
  metadata by the path: Err(InvalidFilename/ENAMETOOLONG)
- metadata of the entry: Ok("a file")
- file_type of the entry says a file: Ok(true)
+ metadata of the entry: Err(InvalidFilename/ENAMETOOLONG)
+ file_type of the entry says a file: Err(InvalidFilename/ENAMETOOLONG)
