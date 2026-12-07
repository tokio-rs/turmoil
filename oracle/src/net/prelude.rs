//! What the cases of the network share. Each arm compiles this against
//! its own `net`.

use super::net::{TcpListener, TcpStream};
use std::net::SocketAddr;

/// A connection over the loopback: the end that connected, and the end
/// that was accepted.
pub async fn tcp_pair() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let (connected, accepted) = tokio::join!(TcpStream::connect(addr), listener.accept());
    (connected.unwrap(), accepted.unwrap().0)
}

/// An address that nothing listens on: one that a listener had, and gave
/// up. Both arms have a network to themselves, so nothing else takes it.
pub async fn unused_addr() -> SocketAddr {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    listener.local_addr().unwrap()
}
