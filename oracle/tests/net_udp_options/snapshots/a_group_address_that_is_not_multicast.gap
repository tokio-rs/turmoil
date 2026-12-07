# leave-checks-group: Linux does not check that the address is multicast when a group is left, and finds no membership, EADDRNOTAVAIL; turmoil validates the group to leave as it does the group to join, InvalidInput (crates/turmoil-net/src/kernel/mod.rs:358)
  join: Err(InvalidInput)
- leave: Err(AddrNotAvailable)
+ leave: Err(InvalidInput)
