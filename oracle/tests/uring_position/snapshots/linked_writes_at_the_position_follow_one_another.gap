# sqe-flags-rejected: the kernel starts a write that is linked behind another once that one is done, so it goes by the position that the first left; turmoil completes an entry that carries IO_LINK with EINVAL and never runs it, so the second write runs alone, from where the position was (crates/turmoil-io-uring/src/submit.rs:79)
- write XX, linked to a write of YYY: [2, 3]
- position: Ok(5)
- the file: Ok(b"XXYYY56789")
+ write XX, linked to a write of YYY: [-EINVAL, 3]
+ position: Ok(3)
+ the file: Ok(b"YYY3456789")
