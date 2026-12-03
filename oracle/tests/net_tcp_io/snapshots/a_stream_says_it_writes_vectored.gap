# no-vectored-write: tokio's TcpStream and its write halves override is_write_vectored and say true; the shim's stream and both of its write halves leave the default of AsyncWrite, which says false (crates/turmoil-net/src/shim/tokio/net/tcp/stream.rs:362, crates/turmoil-net/src/shim/tokio/net/tcp/split.rs:108, crates/turmoil-net/src/shim/tokio/net/tcp/split_owned.rs:215)
- the stream: true
- its borrowed write half: true
- an owned write half: true
+ the stream: false
+ its borrowed write half: false
+ an owned write half: false
