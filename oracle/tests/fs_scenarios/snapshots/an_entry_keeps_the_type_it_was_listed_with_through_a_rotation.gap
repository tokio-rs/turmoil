# dir-entry-type-not-cached: tokio keeps the type an entry had when the directory was listed, and file_type returns it without a look at the filesystem, so a log is still a file to its entry once its name is rotated away; the shim's file_type takes the type from the metadata of the entry's path as it is now, and fails with ENOENT once the name is gone (crates/turmoil-fs/src/shim/std/fs/mod.rs:417)
  rotate: [Ok(()), Ok(())]
  an entry of the listing: "app.log"
- it is a file: Ok(true)
+ it is a file: Err(NotFound/ENOENT)
  its length: Err(NotFound/ENOENT)
  an entry of the listing: "app.log.1"
  it is a file: Ok(true)
  its length: Ok(8)
