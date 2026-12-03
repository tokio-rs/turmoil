# udp-max-datagram: Linux limits a datagram by the 65535 bytes that an IPv4 packet can be, which leave 65507 for the payload, and refuses more with EMSGSIZE; turmoil limits it by the MTU of the loopback, 65536, and so takes 65508 (crates/turmoil-net/src/kernel/udp.rs:355)
  the sender: 127.0.0.1:<p1>
  the largest: <65507 bytes, fnv 6f3658087858e8c4>
  send_to: Ok(65507)
  received: Ready(Ok((<65507 bytes, fnv 6f3658087858e8c4>, 127.0.0.1:<p1>)))
- one byte more: Err(Uncategorized/EMSGSIZE)
- received: Pending
+ one byte more: Ok(65508)
+ received: Ready(Ok((<65508 bytes, fnv 523fc9647f128ea9>, 127.0.0.1:<p1>)))
