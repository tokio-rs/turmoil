# no-vectored-write: tokio's write halves override poll_write_vectored and is_write_vectored as their stream does, so they say true and one call takes every buffer; the shim's halves override neither, so the default of AsyncWrite says false and writes the first buffer alone (crates/turmoil-net/src/shim/tokio/net/tcp/split.rs:108, crates/turmoil-net/src/shim/tokio/net/tcp/split_owned.rs:215)
- the borrowed half says it can: true
- the borrowed half writes: Ok(4)
- the peer reads: Ok(b"abcd")
- the owned half says it can: true
- the owned half writes: Ok(4)
- the peer of that reads: Ok(b"abcd")
+ the borrowed half says it can: false
+ the borrowed half writes: Ok(2)
+ the peer reads: Ok(b"ab")
+ the owned half says it can: false
+ the owned half writes: Ok(2)
+ the peer of that reads: Ok(b"ab")
