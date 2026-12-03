# empty-transfer-skips-offset-check: the kernel checks the offset of a transfer before it looks at its length, so a transfer of no bytes at a negative offset other than -1 is EINVAL; turmoil answers a transfer of no bytes with 0 as soon as it has found the descriptor open, and never looks at its offset (crates/turmoil-io-uring/src/sim.rs:263)
  read nothing at the greatest offset: 0
  write nothing at the greatest offset: 0
- read nothing at 1 past the greatest offset: -EINVAL
- write nothing at 1 past the greatest offset: -EINVAL
- read nothing at offset -2: -EINVAL
- write nothing at offset -2: -EINVAL
+ read nothing at 1 past the greatest offset: 0
+ write nothing at 1 past the greatest offset: 0
+ read nothing at offset -2: 0
+ write nothing at offset -2: 0
