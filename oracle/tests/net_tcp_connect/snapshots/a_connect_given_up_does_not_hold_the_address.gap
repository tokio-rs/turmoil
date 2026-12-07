# half-open-child-is-never-reaped: on Linux a connect that is given up leaves nothing bound once the listener is dropped; turmoil sends its SYN at the next tick, resets the socket that the listener made for it, and leaves that socket in the table with the binding of the listener for good; no TCP bind may share a binding, so the bind says AddrInUse. To let one share it, as accepted-socket-holds-the-address asks, would close this gap and leave the socket where it is (crates/turmoil-net/src/kernel/tcp.rs:210, crates/turmoil-net/src/kernel/mod.rs:331)
  connect, polled once: Pending
- bind: Ok(())
+ bind: Err(AddrInUse)
