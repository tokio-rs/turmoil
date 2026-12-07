# fd-numbers-never-reused: real gives a new descriptor the lowest free number, so an entry made for a closed file reaches the file opened next, where turmoil counts descriptors up and never hands a number out again, so the write fails with EBADF (crates/turmoil-fs/src/lib.rs:915)
- the second file takes the number of the first: true
- the write made for the first: 5
+ the second file takes the number of the first: false
+ the write made for the first: -EBADF
  the first file: Ok(b"")
- the second file: Ok(b"hello")
+ the second file: Ok(b"")
