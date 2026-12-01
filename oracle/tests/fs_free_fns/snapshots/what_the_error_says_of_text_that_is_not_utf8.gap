# utf8-error-text: real fails with the error that std keeps for text that is not UTF-8, which says "stream did not contain valid UTF-8" whatever the bytes are; the shim wraps the FromUtf8Error of its own conversion, which says where the first bad byte is (crates/turmoil-fs/src/shim/std/fs/mod.rs:318)
- read_to_string: Err("stream did not contain valid UTF-8")
+ read_to_string: Err("invalid utf-8 sequence of 1 bytes from index 3")
