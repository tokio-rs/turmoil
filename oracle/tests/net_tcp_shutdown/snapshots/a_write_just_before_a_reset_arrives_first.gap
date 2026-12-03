# reset-discards-unsent: real has sent the bytes of a write by the time a drop with unread data sends its reset, so the peer reads them and then the reset, where turmoil sends nothing before its next tick and removes a socket dropped with unread data at once, with all it had yet to send; were they sent, reset-discards-received would still empty them from the peer's receive buffer when the reset arrives, so this gap stays until both causes are closed (crates/turmoil-net/src/kernel/tcp.rs:556 and :743)
- read: Ok(b"reply")
+ read: Err(ConnectionReset)
  read again: Err(ConnectionReset)
