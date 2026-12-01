# fd-numbers-never-reused: Linux gives a new descriptor the lowest number that is free, so the number of one that was closed is that of the next one opened, and an entry made for the first reaches the second; turmoil counts the numbers up and never hands one out again, so the entry finds nothing open and fails with EBADF (crates/turmoil-fs/src/lib.rs:915)
- the second has the number: true
- fsync: 0
+ the second has the number: false
+ fsync: -EBADF
