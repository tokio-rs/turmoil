use super::*;
use std::future::poll_fn;
use std::io;
use std::net::{IpAddr, SocketAddr};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_test::task;

/// A listener bound to `addr`, and the address that it tells.
async fn listen(addr: &str) -> (net::TcpListener, SocketAddr) {
    let listener = net::TcpListener::bind(addr).await.unwrap();
    let local = listener.local_addr().unwrap();
    (listener, local)
}

/// An address that nothing listens on: one that a listener had, and gave up.
async fn given_up(addr: &str) -> SocketAddr {
    listen(addr).await.1
}

/// How binding a listener to `addr` goes. The listener is dropped at once.
async fn bind(addr: impl net::ToSocketAddrs) -> io::Result<()> {
    net::TcpListener::bind(addr).await.map(drop)
}

/// How connecting to `addr` goes. The connection is dropped at once.
async fn connect(addr: impl net::ToSocketAddrs) -> io::Result<()> {
    net::TcpStream::connect(addr).await.map(drop)
}

/// The host that a connection to `addr` tells as its peer.
async fn peer_of(addr: impl net::ToSocketAddrs) -> io::Result<IpAddr> {
    let peer = net::TcpStream::connect(addr).await?.peer_addr()?;
    Ok(peer.ip())
}

/// How an attempt went, leaving what it made where it is.
fn outcome<T>(attempt: &io::Result<T>) -> Result<(), &io::Error> {
    attempt.as_ref().map(|_| ())
}

/// Connects to `to`, has `listener` accept, and notes the addresses that the
/// listener and both ends of the connection tell.
async fn meet(t: &mut Transcript, listener: &net::TcpListener, to: impl net::ToSocketAddrs) {
    t.note("the listener", listener.local_addr());
    let client = net::TcpStream::connect(to).await;
    t.note("connect", outcome(&client));
    let Ok(client) = client else { return };
    let (server, peer) = listener.accept().await.unwrap();
    t.note("the client, of itself", client.local_addr());
    t.note("the client, of its peer", client.peer_addr());
    t.note("the server, of itself", server.local_addr());
    t.note("the server, of its peer", server.peer_addr());
    t.note("the listener, of who it accepted", peer);
}

/// Both ends of a connection tell the same two addresses, each from its side.
async fn both_ends_agree_on_the_addresses(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    meet(t, &listener, addr).await;
}

/// Both ends of a connection over `::1` tell the same two addresses of IPv6.
async fn both_ends_agree_over_ipv6(t: &mut Transcript) {
    let (listener, addr) = listen("[::1]:0").await;
    meet(t, &listener, addr).await;
}

/// A port that nothing listens on refuses a connection, on either loopback.
/// So does port 0, which nothing can listen on.
async fn nobody_listening_refuses(t: &mut Transcript) {
    t.note("on 127.0.0.1", connect(given_up("127.0.0.1:0").await).await);
    t.note("on ::1", connect(given_up("[::1]:0").await).await);
    t.note("on port 0", connect("127.0.0.1:0").await);
}

/// All of 127.0.0.0/8 is the host, and its clients come from 127.0.0.1. But a
/// listener on one address is not reached at another, nor over IPv6.
async fn a_listener_is_reached_at_its_address_alone(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.2:0").await;
    meet(t, &listener, addr).await;
    t.note("at 127.0.0.1", connect(("127.0.0.1", addr.port())).await);
    t.note("at ::1", connect(("::1", addr.port())).await);
}

/// The host has a loopback and nothing else: no route leads to an address
/// beyond it.
async fn no_route_beyond_the_host(t: &mut Transcript) {
    t.note("to 192.0.2.1", connect("192.0.2.1:80").await);
    t.note("to 2001:db8::1", connect("[2001:db8::1]:80").await);
}

/// A port takes one listener on an address, and none on the wildcard address
/// beside it. Other addresses and UDP are free, and a drop frees the address.
async fn a_second_listener_on_one_port(t: &mut Transcript) {
    let (first, addr) = listen("127.0.0.1:0").await;
    t.note("the same address", bind(addr).await);
    t.note("the wildcard address", bind(("0.0.0.0", addr.port())).await);
    t.note("another address", bind(("127.0.0.2", addr.port())).await);
    t.note("the loopback of IPv6", bind(("::1", addr.port())).await);
    let udp = net::UdpSocket::bind(addr).await;
    t.note("the same address, for UDP", udp.map(drop));
    drop(first);
    t.note("the same address, with the first dropped", bind(addr).await);
}

/// A listener on `[::]` listens for IPv4 too. So it holds its port in both
/// families, and a listener of IPv4 keeps `[::]` off its port.
async fn a_v6_wildcard_listener_holds_the_port_for_ipv4(t: &mut Transcript) {
    let (wildcard, addr) = listen("[::]:0").await;
    let port = addr.port();
    t.note("::1", bind(("::1", port)).await);
    t.note("0.0.0.0", bind(("0.0.0.0", port)).await);
    t.note("127.0.0.1", bind(("127.0.0.1", port)).await);
    drop(wildcard);
    let _v4 = net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
    t.note("[::], beside a listener on 127.0.0.1", bind(addr).await);
}

/// An address that is not the host's cannot be bound.
async fn an_address_the_host_does_not_have(t: &mut Transcript) {
    t.note("192.0.2.1", bind("192.0.2.1:0").await);
    t.note("2001:db8::1", bind("[2001:db8::1]:0").await);
}

/// Linux lets a listener bind a group address of IPv4, where no connection
/// can reach it, and calls one of IPv6 invalid. That one is `ff05::1`, which
/// a datagram socket can bind: a group of a link, like `ff02::1`, is invalid
/// for any socket that names no link.
async fn a_listener_on_a_group_address(t: &mut Transcript) {
    t.note("224.0.0.1", bind("224.0.0.1:0").await);
    t.note("ff05::1", bind("[ff05::1]:0").await);
}

/// Tokio sets `SO_REUSEADDR` on a listener. So the address of a dropped one
/// can be bound again, whatever has become of a connection that it accepted.
async fn an_accepted_connection_does_not_hold_the_address(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let client = net::TcpStream::connect(addr).await.unwrap();
    let (server, _) = listener.accept().await.unwrap();
    drop(listener);
    t.note("with both ends open", bind(addr).await);
    drop(server);
    settle().await;
    t.note("with the server's end dropped", bind(addr).await);
    drop(client);
    settle().await;
    t.note("with both ends dropped", bind(addr).await);
}

/// A connect that is given up while it waits leaves nothing that holds the
/// address of the listener: with the listener dropped, it can be bound again.
async fn a_connect_given_up_does_not_hold_the_address(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut connecting = task::spawn(net::TcpStream::connect(addr));
    t.note("connect, polled once", connecting.poll().map_ok(drop));
    drop(connecting);
    settle().await;
    drop(listener);
    t.note("bind", bind(addr).await);
}

/// The system makes a connection, not the listener: a connect is complete
/// before any accept, and what the client writes then is read after one.
async fn a_client_connects_and_writes_before_the_accept(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let client = net::TcpStream::connect(addr).await;
    t.note("connect", outcome(&client));
    let Ok(mut client) = client else { return };
    t.note("write", client.write_all(b"early").await);
    let (mut server, _) = listener.accept().await.unwrap();
    let mut buf = [0; 5];
    let read = server.read_exact(&mut buf).await;
    t.note("read, once accepted", read.map(|_| Bytes(buf)));
}

/// A connection is made when the system makes it, whenever its connect is
/// polled next: the peer may have written and left by then.
async fn a_connect_polled_late_still_has_its_connection(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut connecting = task::spawn(net::TcpStream::connect(addr));
    t.note("connect, polled once", connecting.poll().map_ok(drop));
    let (mut server, _) = listener.accept().await.unwrap();
    server.write_all(b"hello").await.unwrap();
    drop(server);
    settle().await;
    let client = connecting.await;
    t.note("connect, awaited then", outcome(&client));
    let Ok(mut client) = client else { return };
    let mut rest = Vec::new();
    let read = client.read_to_end(&mut rest).await;
    t.note("read to the end", read.map(|_| Bytes(rest)));
}

/// A connection that was made and then reset, by a listener dropped without
/// accepting it, was not refused: its connect, polled next, tells of a reset.
async fn a_connect_polled_late_tells_of_a_reset(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut connecting = task::spawn(net::TcpStream::connect(addr));
    t.note("connect, polled once", connecting.poll().map_ok(drop));
    settle().await;
    drop(listener);
    settle().await;
    t.note("connect, awaited then", connecting.await.map(drop));
}

/// A client that wrote and left before it was accepted is accepted all the
/// same, with what it wrote and then the end.
async fn a_client_gone_before_the_accept(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut client = net::TcpStream::connect(addr).await.unwrap();
    client.write_all(b"bye").await.unwrap();
    drop(client);
    settle().await;
    let accept = listener.accept().await;
    t.note("accept", outcome(&accept));
    let Ok((mut server, _)) = accept else { return };
    let mut rest = Vec::new();
    let read = server.read_to_end(&mut rest).await;
    t.note("read to the end", read.map(|_| Bytes(rest)));
}

/// Connections wait for the listener in the order they were made, and are
/// accepted in it.
async fn connections_are_accepted_in_order(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut clients = Vec::new();
    for _ in 0..3 {
        clients.push(net::TcpStream::connect(addr).await.unwrap());
        // A connect is done when the client hears back. The listener has
        // the connection a moment later, when the client's answer arrives.
        settle().await;
    }
    let made: Vec<_> = clients.iter().map(|client| client.local_addr()).collect();
    t.note("made", made);
    let mut accepted = Vec::new();
    for _ in 0..3 {
        accepted.push(listener.accept().await.map(|(_, peer)| peer));
    }
    t.note("accepted", accepted);
}

/// An accept waits while nobody connects, and is done when somebody does.
/// Giving up on one loses nothing.
async fn an_accept_waits_for_a_connection(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let waited = soon(listener.accept()).await;
    t.note("with nobody connecting", waited.map_ok(|(_, peer)| peer));
    let (accepted, client) = tokio::join!(listener.accept(), net::TcpStream::connect(addr));
    t.note("a client", client.and_then(|client| client.local_addr()));
    t.note("as it connects", accepted.map(|(_, peer)| peer));
}

/// Several tasks may wait in `accept` at once. A connection wakes them all,
/// and goes to the first that looks: the others wait on.
async fn accept_wakes_every_task_that_waits(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut first = task::spawn(listener.accept());
    let mut last = task::spawn(listener.accept());
    t.note("the first waits", first.poll().is_pending());
    t.note("the last waits", last.poll().is_pending());
    let client = net::TcpStream::connect(addr).await.unwrap();
    settle().await;
    t.note("the first is woken", first.is_woken());
    t.note("the last is woken", last.is_woken());
    t.note("a client", client.local_addr());
    t.note("the first, polled", first.poll().map_ok(|(_, peer)| peer));
    t.note("the last, polled", last.poll().map_ok(|(_, peer)| peer));
}

/// Dropping a listener resets the connections that it never accepted.
async fn a_dropped_listener_resets_what_it_never_accepted(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut reader = net::TcpStream::connect(addr).await.unwrap();
    let mut writer = net::TcpStream::connect(addr).await.unwrap();
    drop(listener);
    settle().await;
    t.note("a read on one", reader.read(&mut [0; 1]).await);
    t.note("a write on another", writer.write_all(b"x").await);
}

/// A connection that was accepted is its own: it carries bytes both ways
/// after its listener is dropped.
async fn an_accepted_connection_outlives_its_listener(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut client = net::TcpStream::connect(addr).await.unwrap();
    let (mut server, _) = listener.accept().await.unwrap();
    drop(listener);
    settle().await;
    let mut buf = [0; 4];
    t.note("the client writes", client.write_all(b"ping").await);
    let read = server.read_exact(&mut buf).await;
    t.note("the server reads", read.map(|_| Bytes(buf)));
    t.note("the server writes", server.write_all(b"pong").await);
    let read = client.read_exact(&mut buf).await;
    t.note("the client reads", read.map(|_| Bytes(buf)));
}

/// A listener on the wildcard address is reached at an address of the host,
/// which is the one that the accepted end tells.
async fn a_wildcard_listener_over_loopback(t: &mut Transcript) {
    let (listener, addr) = listen("0.0.0.0:0").await;
    meet(t, &listener, ("127.0.0.1", addr.port())).await;
}

/// A listener on `[::]` is reached at `::1`, which is the address that the
/// accepted end tells.
async fn a_v6_wildcard_listener_over_loopback(t: &mut Transcript) {
    let (listener, addr) = listen("[::]:0").await;
    meet(t, &listener, ("::1", addr.port())).await;
}

/// As a destination, the unspecified address is the host itself: Linux
/// connects to the loopback of the family, which the client tells as its peer.
async fn connecting_to_the_unspecified_address(t: &mut Transcript) {
    let (_v4, v4) = listen("127.0.0.1:0").await;
    let (_v6, v6) = listen("[::1]:0").await;
    t.note("0.0.0.0 leads to", peer_of(("0.0.0.0", v4.port())).await);
    t.note(":: leads to", peer_of(("::", v6.port())).await);
}

/// So a listener on the wildcard address is reached at the very address it
/// tells, and both ends then tell the loopback.
async fn a_wildcard_listener_is_reached_at_the_address_it_tells(t: &mut Transcript) {
    let (listener, addr) = listen("0.0.0.0:0").await;
    meet(t, &listener, addr).await;
}

/// A listener on `[::]` takes the clients of IPv4 too, and tells their
/// addresses, and its own, as IPv4-mapped ones.
async fn an_ipv4_client_reaches_a_v6_wildcard_listener(t: &mut Transcript) {
    let (listener, addr) = listen("[::]:0").await;
    meet(t, &listener, ("127.0.0.1", addr.port())).await;
}

/// An IPv4-mapped address takes a connection over IPv4, to a listener of
/// IPv4. The client tells mapped addresses, and the listener a client of IPv4.
async fn a_mapped_address_reaches_an_ipv4_listener(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    meet(t, &listener, ("::ffff:127.0.0.1", addr.port())).await;
}

/// `poll_accept` is pending while nobody connects, wakes its task when
/// somebody does, has the connection then, and is pending again.
async fn poll_accept_waits_for_a_connection(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut accept = task::spawn(poll_fn(|cx| listener.poll_accept(cx)));
    let polled = accept.poll().map_ok(|(_, peer)| peer);
    t.note("with nobody connecting", polled);
    let client = net::TcpStream::connect(addr).await.unwrap();
    settle().await;
    t.note("a client", client.local_addr());
    t.note("woken", accept.is_woken());
    t.note("polled again", accept.poll().map_ok(|(_, peer)| peer));
    t.note("and once more", accept.poll().map_ok(|(_, peer)| peer));
}

/// Of the tasks that polled `poll_accept`, only the last is woken by a
/// connection.
async fn poll_accept_wakes_the_last_to_poll(t: &mut Transcript) {
    let (listener, addr) = listen("127.0.0.1:0").await;
    let mut first = task::spawn(poll_fn(|cx| listener.poll_accept(cx)));
    let mut last = task::spawn(poll_fn(|cx| listener.poll_accept(cx)));
    t.note("the first waits", first.poll().is_pending());
    t.note("the last waits", last.poll().is_pending());
    let _client = net::TcpStream::connect(addr).await.unwrap();
    settle().await;
    t.note("the first is woken", first.is_woken());
    t.note("the last is woken", last.is_woken());
}

cases!(
    both_ends_agree_on_the_addresses,
    both_ends_agree_over_ipv6,
    nobody_listening_refuses,
    a_listener_is_reached_at_its_address_alone,
    no_route_beyond_the_host,
    a_second_listener_on_one_port,
    a_v6_wildcard_listener_holds_the_port_for_ipv4,
    an_address_the_host_does_not_have,
    a_listener_on_a_group_address,
    an_accepted_connection_does_not_hold_the_address,
    a_connect_given_up_does_not_hold_the_address,
    a_client_connects_and_writes_before_the_accept,
    a_connect_polled_late_still_has_its_connection,
    a_connect_polled_late_tells_of_a_reset,
    a_client_gone_before_the_accept,
    connections_are_accepted_in_order,
    an_accept_waits_for_a_connection,
    accept_wakes_every_task_that_waits,
    a_dropped_listener_resets_what_it_never_accepted,
    an_accepted_connection_outlives_its_listener,
    a_wildcard_listener_over_loopback,
    a_v6_wildcard_listener_over_loopback,
    connecting_to_the_unspecified_address,
    a_wildcard_listener_is_reached_at_the_address_it_tells,
    an_ipv4_client_reaches_a_v6_wildcard_listener,
    a_mapped_address_reaches_an_ipv4_listener,
    poll_accept_waits_for_a_connection,
    poll_accept_wakes_the_last_to_poll,
);
