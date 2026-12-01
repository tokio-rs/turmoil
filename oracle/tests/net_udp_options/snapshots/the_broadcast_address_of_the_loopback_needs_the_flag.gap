# subnet-broadcast: Linux knows 127.255.255.255 as the broadcast address of the loopback's network, and wants SO_BROADCAST for it; turmoil knows 255.255.255.255 alone as broadcast, and sends there as to any address of the loopback (crates/turmoil-net/src/kernel/packet.rs:52)
- without the flag: Err(PermissionDenied)
+ without the flag: Ok(5)
  with it: Ok(5)
