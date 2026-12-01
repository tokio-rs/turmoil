# dir-entry-found-by-path: std on glibc holds the listed directory open and looks the name of an entry up in it, so the metadata of the entry are those of its file wherever the directory has been renamed to; the shim looks up the path the directory was listed by with the name joined to it, which leads nowhere after the rename and to another file once one is there (crates/turmoil-fs/src/shim/std/fs/mod.rs:411)
  the path of the entry: "<root>/dir/file"
  the length by that path: Err(NotFound/ENOENT)
- the length by the entry: Ok(5)
+ the length by the entry: Err(NotFound/ENOENT)
  with another file there, by that path: Ok(11)
- and by the entry: Ok(5)
+ and by the entry: Ok(11)
