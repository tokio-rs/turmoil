# sqe-flags-rejected: real runs an entry with IO_LINK, IO_HARDLINK or IO_DRAIN that has nothing to wait for like any other; turmoil completes it with EINVAL and never runs it (crates/turmoil-io-uring/src/submit.rs:79)
  push a link of one: [Ok(())]
  submit a link of one: Ok(1)
- a link of one: [1]
+ a link of one: [-EINVAL]
  push a hard link of one: [Ok(())]
  submit a hard link of one: Ok(1)
- a hard link of one: [1]
+ a hard link of one: [-EINVAL]
  push a drain: [Ok(())]
  submit a drain: Ok(1)
- a drain: [1]
- the file: Ok(b"abc")
+ a drain: [-EINVAL]
+ the file: Ok(b"")
