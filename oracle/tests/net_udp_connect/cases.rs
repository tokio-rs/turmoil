use super::*;
use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::task::Poll;

/// Where a case binds: the loopback of a family, on a port to be picked.
const V4: &str = "127.0.0.1:0";
const V6: &str = "[::1]:0";

/// A socket bound to `addr`, and the address it got.
async fn bound(addr: impl net::ToSocketAddrs) -> (net::UdpSocket, SocketAddr) {
    let socket = net::UdpSocket::bind(addr).await.unwrap();
    let addr = socket.local_addr().unwrap();
    (socket, addr)
}

/// Three sockets on the loopback, each with its address.
async fn three() -> [(net::UdpSocket, SocketAddr); 3] {
    [bound(V4).await, bound(V4).await, bound(V4).await]
}

/// Two sockets bound to `addr`, each connected to the other.
async fn pair(addr: &str) -> (net::UdpSocket, net::UdpSocket) {
    let ((a, a_addr), (b, b_addr)) = (bound(addr).await, bound(addr).await);
    a.connect(b_addr).await.unwrap();
    b.connect(a_addr).await.unwrap();
    (a, b)
}

/// A socket on the loopback, and the address of a closed port there: one
/// that a socket had, and gave up. No case binds port 0 after that, so the
/// port is handed to no other socket.
async fn beside_a_closed_port() -> (net::UdpSocket, SocketAddr) {
    let ((gone, closed), (socket, _)) = (bound(V4).await, bound(V4).await);
    drop(gone);
    settle().await;
    (socket, closed)
}

/// A socket on the loopback, connected to a closed port.
async fn connected_to_a_closed_port() -> net::UdpSocket {
    let (socket, closed) = beside_a_closed_port().await;
    socket.connect(closed).await.unwrap();
    socket
}

/// The datagram that `socket` receives, if one comes soon.
async fn heard(socket: &net::UdpSocket) -> Poll<io::Result<Bytes<Vec<u8>>>> {
    let mut buf = [0; 32];
    let received = soon(socket.recv(&mut buf)).await;
    received.map_ok(|n| Bytes(buf[..n].to_vec()))
}

/// The datagram that `socket` receives and who sent it, if one comes soon.
async fn heard_from(socket: &net::UdpSocket) -> Poll<io::Result<(Bytes<Vec<u8>>, SocketAddr)>> {
    let mut buf = [0; 32];
    let received = soon(socket.recv_from(&mut buf)).await;
    received.map_ok(|(n, from)| (Bytes(buf[..n].to_vec()), from))
}

/// Connects a socket on `[::]` to a v4 socket on the loopback, which
/// `loopback` names to it, and sends there. Notes what the v6 socket then
/// tells of its peer and of itself, and who the v4 socket hears from.
async fn reach_a_v4_socket(t: &mut Transcript, loopback: impl Into<IpAddr>) {
    let ((b, b_addr), (a, a_addr)) = (bound(V4).await, bound("[::]:0").await);
    t.note("the v4 socket", b_addr);
    t.note("the v6 socket", a_addr);
    t.note("connect", a.connect((loopback.into(), b_addr.port())).await);
    t.note("peer_addr", a.peer_addr());
    t.note("local_addr", a.local_addr());
    t.note("send", a.send(b"hello").await);
    t.note("the v4 socket, recv_from", heard_from(&b).await);
}

/// What one end of a connected pair sends, the other receives, both ways.
async fn a_connected_pair_exchanges_datagrams(t: &mut Transcript) {
    let (a, b) = pair(V4).await;
    t.note("send", a.send(b"ping").await);
    t.note("recv", heard(&b).await);
    t.note("send back", b.send(b"pong").await);
    t.note("recv back", heard(&a).await);
}

/// Each end of a connected pair has the address of the other as its peer,
/// and that is where its datagrams come from.
async fn a_connected_pair_agrees_on_the_addresses(t: &mut Transcript) {
    let (a, b) = pair(V4).await;
    t.note("one end, of itself", a.local_addr());
    t.note("one end, of its peer", a.peer_addr());
    t.note("the other end, of itself", b.local_addr());
    t.note("the other end, of its peer", b.peer_addr());
    a.send(b"ping").await.unwrap();
    t.note("the other end, of who sent", heard_from(&b).await);
}

/// The loopback of IPv6 carries a connected pair as that of IPv4 does.
async fn a_connected_pair_over_ipv6(t: &mut Transcript) {
    let (a, b) = pair(V6).await;
    t.note("one end, of itself", a.local_addr());
    t.note("one end, of its peer", a.peer_addr());
    t.note("send", a.send(b"ping").await);
    t.note("recv_from", heard_from(&b).await);
}

/// On a connected pair, a send that does not wait goes out, and a recv
/// that does not wait finds what has arrived, and nothing before.
async fn a_connected_pair_without_waiting(t: &mut Transcript) {
    let (a, b) = pair(V4).await;
    let mut buf = [0; 16];
    settle().await;
    t.note("try_recv, before anything is sent", b.try_recv(&mut buf));
    t.note("try_send", a.try_send(b"ping"));
    settle().await;
    let received = b.try_recv(&mut buf).map(|n| Bytes(&buf[..n]));
    t.note("try_recv, once it has arrived", received);
}

/// A socket has no peer until it connects, and then tells which.
async fn peer_addr_before_and_after_connect(t: &mut Transcript) {
    let ((a, _), (_b, b_addr)) = (bound(V4).await, bound(V4).await);
    t.note("the peer to be", b_addr);
    t.note("before connect", a.peer_addr());
    t.note("connect", a.connect(b_addr).await);
    t.note("after connect", a.peer_addr());
}

/// A socket that has not connected has nowhere to send to: Linux asks
/// for a destination address.
async fn send_without_connect(t: &mut Transcript) {
    let (a, _) = bound(V4).await;
    t.note("send", a.send(b"hello").await);
    settle().await;
    t.note("try_send", a.try_send(b"hello"));
}

/// A socket that has not connected still receives, from anyone. Tokio
/// documents that `recv` fails then. On Linux it does not.
async fn recv_without_connect(t: &mut Transcript) {
    let ((a, a_addr), (b, _)) = (bound(V4).await, bound(V4).await);
    t.note("send_to", b.send_to(b"hello", a_addr).await);
    t.note("recv", heard(&a).await);
}

/// A connected socket hears its peer alone, an address and a port: what
/// another port or another address sends it is dropped, not kept for later.
async fn a_connected_socket_ignores_other_senders(t: &mut Transcript) {
    let [(a, a_addr), (b, b_addr), (other, other_addr)] = three().await;
    let (twin, twin_addr) = bound(("127.0.0.2", b_addr.port())).await;
    t.note("the peer", b_addr);
    t.note("another port", other_addr);
    t.note("another address", twin_addr);
    a.connect(b_addr).await.unwrap();
    t.note("another port sends", other.send_to(b"a port", a_addr).await);
    let sent = twin.send_to(b"an address", a_addr).await;
    t.note("another address sends", sent);
    t.note("recv", heard(&a).await);
    t.note("the peer sends", b.send_to(b"the peer", a_addr).await);
    t.note("recv again", heard(&a).await);
}

/// What arrived before a socket connected is still there to receive,
/// whoever sent it.
async fn a_datagram_from_before_connect_is_still_received(t: &mut Transcript) {
    let [(a, a_addr), (_b, b_addr), (other, other_addr)] = three().await;
    t.note("the peer to be", b_addr);
    t.note("another", other_addr);
    other.send_to(b"early", a_addr).await.unwrap();
    settle().await;
    t.note("connect", a.connect(b_addr).await);
    t.note("recv_from", heard_from(&a).await);
}

/// A connected socket can send elsewhere by address. Its peer stays the
/// same, and hears nothing of it.
async fn send_to_elsewhere_from_a_connected_socket(t: &mut Transcript) {
    let [(a, a_addr), (b, b_addr), (other, other_addr)] = three().await;
    a.connect(b_addr).await.unwrap();
    t.note("the connected socket", a_addr);
    t.note("send_to", a.send_to(b"elsewhere", other_addr).await);
    t.note("elsewhere, recv_from", heard_from(&other).await);
    t.note("send", a.send(b"to the peer").await);
    t.note("the peer, recv", heard(&b).await);
}

/// A socket can connect again: the second address is then its peer, and
/// where it sends.
async fn connecting_again_changes_the_peer(t: &mut Transcript) {
    let [(a, _), (first, first_addr), (second, second_addr)] = three().await;
    t.note("connect", a.connect(first_addr).await);
    t.note("peer_addr", a.peer_addr());
    t.note("connect again", a.connect(second_addr).await);
    t.note("peer_addr, then", a.peer_addr());
    t.note("send", a.send(b"hello").await);
    t.note("the second peer, recv", heard(&second).await);
    t.note("the first peer, recv", heard(&first).await);
}

/// A socket that has connected again no longer hears its first peer.
async fn connecting_again_turns_the_first_peer_away(t: &mut Transcript) {
    let [(a, a_addr), (first, first_addr), (second, second_addr)] = three().await;
    a.connect(first_addr).await.unwrap();
    a.connect(second_addr).await.unwrap();
    t.note("the first sends", first.send_to(b"first", a_addr).await);
    t.note("the second sends", second.send_to(b"second", a_addr).await);
    t.note("recv", heard(&a).await);
    t.note("recv again", heard(&a).await);
}

/// Connecting sends nothing: it works where nothing is bound, and no
/// refusal comes of it.
async fn connecting_to_a_closed_port(t: &mut Transcript) {
    let (a, closed) = beside_a_closed_port().await;
    t.note("connect", a.connect(closed).await);
    t.note("peer_addr", a.peer_addr());
    t.note("recv", heard(&a).await);
}

/// A peer is an address, and no socket in particular: one that is bound
/// there after the connect is sent to, and heard.
async fn the_peer_is_whoever_is_bound_at_its_address(t: &mut Transcript) {
    let (a, closed) = beside_a_closed_port().await;
    let a_addr = a.local_addr().unwrap();
    a.connect(closed).await.unwrap();
    let (late, _) = bound(closed).await;
    t.note("send", a.send(b"ping").await);
    t.note("the late socket, recv", heard(&late).await);
    t.note("the late socket sends", late.send_to(b"pong", a_addr).await);
    t.note("recv", heard(&a).await);
}

/// Linux connects a socket to port 0, and sends there, but tells no peer:
/// a port of 0 is how it knows a socket that has none.
async fn connecting_to_port_zero(t: &mut Transcript) {
    let (a, _) = bound(V4).await;
    t.note("connect", a.connect("127.0.0.1:0").await);
    t.note("peer_addr", a.peer_addr());
    t.note("send", a.send(b"hello").await);
}

/// A datagram to a closed port is answered with a refusal. The next send
/// reports it, once, in place of sending.
async fn a_closed_port_refuses_the_next_send(t: &mut Transcript) {
    let a = connected_to_a_closed_port().await;
    t.note("send", a.send(b"one").await);
    settle().await;
    t.note("the next send", a.send(b"two").await);
    t.note("the send after", a.send(b"three").await);
}

/// A recv is told of the refusal in place of a datagram, once.
async fn a_closed_port_refuses_a_recv(t: &mut Transcript) {
    let a = connected_to_a_closed_port().await;
    t.note("send", a.send(b"hello").await);
    t.note("recv", heard(&a).await);
    t.note("recv again", heard(&a).await);
}

/// A recv that does not wait is not told of the refusal: Tokio has it look
/// for datagrams alone. The refusal stays for the next send.
async fn a_recv_that_does_not_wait_misses_the_refusal(t: &mut Transcript) {
    let a = connected_to_a_closed_port().await;
    t.note("send", a.send(b"hello").await);
    settle().await;
    t.note("try_recv", a.try_recv(&mut [0; 16]));
    t.note("try_send", a.try_send(b"hello"));
}

/// A socket that has not connected is not told of a refusal.
async fn an_unconnected_socket_hears_no_refusal(t: &mut Transcript) {
    let (a, closed) = beside_a_closed_port().await;
    t.note("send_to", a.send_to(b"one", closed).await);
    settle().await;
    t.note("the next send_to", a.send_to(b"two", closed).await);
    t.note("recv", heard(&a).await);
}

/// To a sender that it does not hear, a connected socket is a closed
/// port: Linux answers with a refusal.
async fn a_sender_that_is_not_heard_is_refused(t: &mut Transcript) {
    let [(a, a_addr), (_b, b_addr), (other, _)] = three().await;
    a.connect(b_addr).await.unwrap();
    other.connect(a_addr).await.unwrap();
    t.note("send", other.send(b"one").await);
    settle().await;
    t.note("the next send", other.send(b"two").await);
}

/// A connected socket is not told of the refusal of what it sent elsewhere:
/// Linux looks for a socket connected to the port that refused, and finds none.
async fn a_refusal_from_elsewhere_is_not_reported(t: &mut Transcript) {
    let ((b, b_addr), (a, closed)) = (bound(V4).await, beside_a_closed_port().await);
    a.connect(b_addr).await.unwrap();
    t.note("send_to", a.send_to(b"elsewhere", closed).await);
    settle().await;
    t.note("send", a.send(b"to the peer").await);
    t.note("the peer, recv", heard(&b).await);
}

/// A refusal that is yet to be reported stays with the socket when it
/// connects again: the next send reports it, though its peer is there.
async fn a_refusal_outlives_connecting_again(t: &mut Transcript) {
    let ((b, b_addr), (a, closed)) = (bound(V4).await, beside_a_closed_port().await);
    a.connect(closed).await.unwrap();
    t.note("send", a.send(b"one").await);
    settle().await;
    t.note("connect again", a.connect(b_addr).await);
    t.note("the next send", a.send(b"two").await);
    t.note("the send after", a.send(b"three").await);
    t.note("the peer, recv", heard(&b).await);
}

/// Connecting gives a socket on the wildcard address the address that it
/// sends from: it tells that one, and is no longer reached at another.
async fn connect_gives_a_wildcard_socket_its_address(t: &mut Transcript) {
    let ((a, a_addr), (b, b_addr)) = (bound("0.0.0.0:0").await, bound(V4).await);
    t.note("before connect", a.local_addr());
    t.note("connect", a.connect(b_addr).await);
    t.note("after connect", a.local_addr());
    let sent = b.send_to(b"hello", ("127.0.0.2", a_addr.port())).await;
    t.note("the peer sends to another address", sent);
    t.note("recv", heard(&a).await);
}

/// Linux takes the unspecified address as a destination for the host itself:
/// the peer is then the address that the socket has, here the loopback.
async fn connecting_to_the_unspecified_address(t: &mut Transcript) {
    let ((a, _), (b, b_addr)) = (bound(V4).await, bound(V4).await);
    t.note("the socket there", b_addr);
    let unspecified = (Ipv4Addr::UNSPECIFIED, b_addr.port());
    t.note("connect", a.connect(unspecified).await);
    t.note("peer_addr", a.peer_addr());
    t.note("send", a.send(b"hello").await);
    t.note("the socket there, recv", heard(&b).await);
}

/// Connecting looks for a route to the peer, and a host with nothing but
/// a loopback has none to an address elsewhere.
async fn connecting_to_an_address_with_no_route(t: &mut Transcript) {
    let (a, _) = bound("0.0.0.0:0").await;
    t.note("connect", a.connect("192.0.2.1:9").await);
    t.note("peer_addr", a.peer_addr());
}

/// A socket bound to the loopback of one family cannot connect to an address of
/// the other: a v6 socket bound to an address of IPv6 is of that family alone.
async fn connecting_to_an_address_of_the_other_family(t: &mut Transcript) {
    let ((v4, v4_addr), (v6, v6_addr)) = (bound(V4).await, bound(V6).await);
    t.note("a v4 socket, to a v6 address", v4.connect(v6_addr).await);
    t.note("the v4 socket, of its peer", v4.peer_addr());
    t.note("a v6 socket, to a v4 address", v6.connect(v4_addr).await);
    t.note("the v6 socket, of its peer", v6.peer_addr());
}

/// A v6 socket on the wildcard address is of both families: connected to
/// a v4 address, it tells its peer and itself as v4-mapped addresses.
async fn a_v6_wildcard_socket_connecting_to_a_v4_address(t: &mut Transcript) {
    reach_a_v4_socket(t, Ipv4Addr::LOCALHOST).await
}

/// A v4-mapped address is the v4 address to a v6 socket on the wildcard
/// address: it connects there over IPv4 all the same.
async fn a_v6_wildcard_socket_connecting_to_a_mapped_address(t: &mut Transcript) {
    reach_a_v4_socket(t, Ipv4Addr::LOCALHOST.to_ipv6_mapped()).await
}

cases!(
    a_connected_pair_exchanges_datagrams,
    a_connected_pair_agrees_on_the_addresses,
    a_connected_pair_over_ipv6,
    a_connected_pair_without_waiting,
    peer_addr_before_and_after_connect,
    send_without_connect,
    recv_without_connect,
    a_connected_socket_ignores_other_senders,
    a_datagram_from_before_connect_is_still_received,
    send_to_elsewhere_from_a_connected_socket,
    connecting_again_changes_the_peer,
    connecting_again_turns_the_first_peer_away,
    connecting_to_a_closed_port,
    the_peer_is_whoever_is_bound_at_its_address,
    connecting_to_port_zero,
    a_closed_port_refuses_the_next_send,
    a_closed_port_refuses_a_recv,
    a_recv_that_does_not_wait_misses_the_refusal,
    an_unconnected_socket_hears_no_refusal,
    a_sender_that_is_not_heard_is_refused,
    a_refusal_from_elsewhere_is_not_reported,
    a_refusal_outlives_connecting_again,
    connect_gives_a_wildcard_socket_its_address,
    connecting_to_the_unspecified_address,
    connecting_to_an_address_with_no_route,
    connecting_to_an_address_of_the_other_family,
    a_v6_wildcard_socket_connecting_to_a_v4_address,
    a_v6_wildcard_socket_connecting_to_a_mapped_address,
);
