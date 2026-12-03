# setuid-survives-write: Linux clears the set-user-ID bit of a file that one who is not root writes or empties, so a copy ends up without the bit and write clears it on the file it writes; the shim stamps the times of a file whose bytes change and leaves its mode as it was (crates/turmoil-fs/src/tree.rs:1212)
  copy: Ok(5)
- the two files: ["from 4755 x1 b\"hello\"", "to 755 x1 b\"hello\""]
+ the two files: ["from 4755 x1 b\"hello\"", "to 4755 x1 b\"hello\""]
  write: Ok(())
- the two files then: ["from 755 x1 b\"written\"", "to 755 x1 b\"hello\""]
+ the two files then: ["from 4755 x1 b\"written\"", "to 4755 x1 b\"hello\""]
