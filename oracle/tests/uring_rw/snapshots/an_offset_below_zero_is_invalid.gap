# empty-transfer-skips-offset-check: real checks the offset of a transfer before its length and fails one below zero with EINVAL, where turmoil completes a transfer of no bytes with 0 before it looks at the offset (crates/turmoil-io-uring/src/sim.rs:263)
  read at -2, and at the lowest offset: [-EINVAL, -EINVAL]
  write there: [-EINVAL, -EINVAL]
- read nothing there: [-EINVAL, -EINVAL]
- write nothing there: [-EINVAL, -EINVAL]
+ read nothing there: [0, 0]
+ write nothing there: [0, 0]
  read and write nothing at -1: [0, 0]
  the buffers: [b"....", b"...."]
  the file: Ok(b"0123456789")
