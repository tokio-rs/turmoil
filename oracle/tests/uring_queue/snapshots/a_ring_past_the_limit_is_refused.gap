# no-ring-size-limit: the kernel refuses more than 32768 entries with EINVAL; turmoil rounds any number up to a power of two, and where there is none in a u32 the rounding overflows, which panics in a debug build (crates/turmoil-io-uring/src/lib.rs:185)
- asked for 32769: Err(InvalidInput/EINVAL)
- asked for 65536: Err(InvalidInput/EINVAL)
- asked for 4294967295: Err(InvalidInput/EINVAL)
+ asked for 32769: Ok((65536, 131072))
+ asked for 65536: Ok((65536, 131072))
+ !! panicked
