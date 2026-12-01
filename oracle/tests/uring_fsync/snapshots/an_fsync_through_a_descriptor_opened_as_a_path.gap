# open-flag-ignored: Linux opens with O_PATH a descriptor that an fsync fails on with EBADF, as a read or a write does; the shim reads only the flags that it has a meaning for, and O_PATH is none of them, so the file opens to read as if the flag were not set and the fsync completes with 0 (crates/turmoil-fs/src/tree.rs:213)
- fsync: -EBADF
+ fsync: 0
