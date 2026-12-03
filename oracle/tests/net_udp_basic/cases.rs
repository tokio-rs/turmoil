use super::*;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use tokio_test::task::spawn;

/// A socket bound to `addr`, and the address it then has.
async fn bound(addr: impl net::ToSocketAddrs) -> (net::UdpSocket, SocketAddr) {
    let socket = net::UdpSocket::bind(addr).await.unwrap();
    let addr = socket.local_addr().unwrap();
    (socket, addr)
}

/// What binding a socket to `addr` comes to: the address it had, for as
/// long as this took.
async fn bind(addr: impl net::ToSocketAddrs) -> io::Result<SocketAddr> {
    net::UdpSocket::bind(addr).await?.local_addr()
}

/// The next datagram of `socket`, and the address it came from.
async fn datagram(socket: &net::UdpSocket) -> io::Result<(Bytes<Vec<u8>>, SocketAddr)> {
    let mut buf = vec![0; 1 << 16];
    let (n, from) = socket.recv_from(&mut buf).await?;
    buf.truncate(n);
    Ok((Bytes(buf), from))
}

/// `len` bytes that tell where in the datagram they are.
fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|at| (at % 251) as u8).collect()
}

/// Binds a socket to `wildcard` and a peer to `loopback`, has the peer send
/// to the socket at `loopback` and the socket answer, and notes what the
/// socket tells of itself before and after.
async fn reach_a_wildcard_socket(t: &mut Transcript, wildcard: &str, loopback: &str) {
    let (wildcard, addr) = bound((wildcard, 0)).await;
    t.note("bound", addr);
    let (peer, peer_addr) = bound((loopback, 0)).await;
    t.note("a peer", peer_addr);
    let at_the_loopback = (loopback, addr.port());
    t.note(
        "the peer sends",
        peer.send_to(b"ping", at_the_loopback).await,
    );
    t.note("received", datagram(&wildcard).await);
    t.note("the answer", wildcard.send_to(b"pong", peer_addr).await);
    t.note("the peer receives", datagram(&peer).await);
    t.note("bound, after that", wildcard.local_addr());
}

/// A datagram is received as it was sent, with the address of its sender:
/// the one that `local_addr` tells the sender of.
async fn a_datagram_arrives_with_the_address_of_its_sender(t: &mut Transcript) {
    let receiver = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sender = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let to = receiver.local_addr().unwrap();
    t.note("the receiver", to);
    t.note("the sender", sender.local_addr());
    t.note("send_to", sender.send_to(b"hello", to).await);
    let mut buf = [0; 16];
    let received = receiver.recv_from(&mut buf).await;
    let received = received.map(|(n, from)| (Bytes(&buf[..n]), from));
    t.note("recv_from", received);
}

/// Each send is a datagram, and a receive takes one, however much room
/// its buffer has.
async fn datagrams_keep_their_boundaries(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, _) = bound("127.0.0.1:0").await;
    for sent in [&b"one"[..], b"two two", b"3"] {
        t.note("send_to", sender.send_to(sent, to).await);
    }
    let mut buf = [0; 64];
    for _ in 0..3 {
        let received = receiver.recv_from(&mut buf).await;
        t.note("recv_from", received.map(|(n, _)| Bytes(&buf[..n])));
    }
    t.note("a fourth", soon(receiver.recv_from(&mut buf)).await);
}

/// Datagrams from one socket are received in the order they were sent.
async fn datagrams_arrive_in_the_order_sent(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, _) = bound("127.0.0.1:0").await;
    for number in 0..10 {
        sender.send_to(&[number], to).await.unwrap();
    }
    let mut order = Vec::new();
    let mut buf = [0; 1];
    for _ in 0..10 {
        receiver.recv_from(&mut buf).await.unwrap();
        order.push(buf[0]);
    }
    t.note("received", order);
}

/// A datagram longer than the buffer is cut to fit, and what did not fit
/// is gone. A buffer with no room at all still takes a datagram.
async fn a_datagram_longer_than_the_buffer_is_cut(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, from) = bound("127.0.0.1:0").await;
    t.note("the sender", from);
    for sent in [&b"0123456789"[..], b"abcdef", b"xy"] {
        sender.send_to(sent, to).await.unwrap();
    }
    let mut buf = [0; 4];
    let cut = receiver.recv_from(&mut buf).await;
    let cut = cut.map(|(n, from)| (Bytes(&buf[..n]), from));
    t.note("into four bytes", cut);
    t.note("into none", receiver.recv_from(&mut []).await);
    t.note("the next", datagram(&receiver).await);
}

/// A datagram may be empty. It is sent and received like any other.
async fn an_empty_datagram_is_a_datagram(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, from) = bound("127.0.0.1:0").await;
    t.note("the sender", from);
    t.note("an empty one", sender.send_to(b"", to).await);
    t.note("one that is not", sender.send_to(b"after", to).await);
    t.note("received", datagram(&receiver).await);
    t.note("received", datagram(&receiver).await);
}

/// `recv_from` waits while there is no datagram, and one wakes it.
async fn recv_from_waits_for_a_datagram(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, from) = bound("127.0.0.1:0").await;
    t.note("the sender", from);
    let mut receiving = spawn(datagram(&receiver));
    t.note("with nothing sent", receiving.poll());
    settle().await;
    t.note("woken with nothing sent", receiving.is_woken());
    sender.send_to(b"hello", to).await.unwrap();
    settle().await;
    t.note("woken by a datagram", receiving.is_woken());
    t.note("then", receiving.poll());
}

/// A `recv_from` that is dropped while it waits takes nothing with it: a
/// datagram that comes later is there for the next one.
async fn a_receive_that_gave_up_loses_nothing(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, from) = bound("127.0.0.1:0").await;
    t.note("the sender", from);
    t.note("with nothing sent", soon(datagram(&receiver)).await);
    sender.send_to(b"late", to).await.unwrap();
    t.note("the next", datagram(&receiver).await);
}

/// A datagram that was sent is on its way whatever becomes of its sender:
/// it is received after the sender is closed, with the address that it had.
async fn a_datagram_outlives_its_sender(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, from) = bound("127.0.0.1:0").await;
    t.note("the sender", from);
    t.note("send_to", sender.send_to(b"hello", to).await);
    drop(sender);
    t.note("received", datagram(&receiver).await);
}

/// A datagram over IPv4 holds up to 65507 bytes: what the 65535 of a
/// packet leave after its headers. One byte more is refused.
async fn the_largest_ipv4_datagram_crosses(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let (sender, from) = bound("127.0.0.1:0").await;
    t.note("the sender", from);
    let largest = payload(65507);
    t.note("the largest", Bytes(&largest));
    t.note("send_to", sender.send_to(&largest, to).await);
    t.note("received", soon(datagram(&receiver)).await);
    t.note("one byte more", sender.send_to(&payload(65508), to).await);
    t.note("received", soon(datagram(&receiver)).await);
}

/// A datagram over IPv6 holds up to 65527 bytes, more than the loopback
/// takes in a packet: it crosses in fragments. One byte more is refused.
async fn the_largest_ipv6_datagram_crosses(t: &mut Transcript) {
    let (receiver, to) = bound("[::1]:0").await;
    let (sender, from) = bound("[::1]:0").await;
    t.note("the sender", from);
    let largest = payload(65527);
    t.note("the largest", Bytes(&largest));
    t.note("send_to", sender.send_to(&largest, to).await);
    t.note("received", soon(datagram(&receiver)).await);
    t.note("one byte more", sender.send_to(&payload(65528), to).await);
    t.note("received", soon(datagram(&receiver)).await);
}

/// The datagrams of several sockets queue at one, in the order they were
/// sent, each with the address of its own sender.
async fn several_senders_reach_one_socket(t: &mut Transcript) {
    let (receiver, to) = bound("127.0.0.1:0").await;
    let mut senders = Vec::new();
    for name in ["first", "second", "third"] {
        let (sender, from) = bound("127.0.0.1:0").await;
        t.note(name, from);
        sender.send_to(name.as_bytes(), to).await.unwrap();
        // A sender that closed could leave its port to the next.
        senders.push(sender);
    }
    for _ in 0..3 {
        t.note("received", datagram(&receiver).await);
    }
}

/// A port that a socket has is refused to a second one at the same
/// address, until the first is closed.
async fn a_port_in_use_refuses_a_second_socket(t: &mut Transcript) {
    let (first, addr) = bound("127.0.0.1:0").await;
    t.note("the first", addr);
    t.note("a second", bind(addr).await);
    drop(first);
    t.note("once the first is closed", bind(addr).await);
}

/// The wildcard address takes a port at every address: neither it nor an
/// address gets a port that the other has.
async fn a_wildcard_and_an_address_do_not_share_a_port(t: &mut Transcript) {
    let (_at_an_address, addr) = bound("127.0.0.1:0").await;
    t.note("an address", addr);
    let wildcard = (Ipv4Addr::UNSPECIFIED, addr.port());
    t.note("the wildcard, on its port", bind(wildcard).await);
    let (_at_the_wildcard, addr) = bound("0.0.0.0:0").await;
    t.note("the wildcard", addr);
    let loopback = (Ipv4Addr::LOCALHOST, addr.port());
    t.note("an address, on its port", bind(loopback).await);
}

/// Two addresses of the loopback each have the port for themselves, and a
/// datagram reaches the socket at the address it was sent to.
async fn two_loopback_addresses_share_a_port(t: &mut Transcript) {
    let (one, at_one) = bound("127.0.0.1:0").await;
    let (two, at_two) = bound(("127.0.0.2", at_one.port())).await;
    t.note("one", at_one);
    t.note("two", at_two);
    let (sender, from) = bound("127.0.0.1:0").await;
    t.note("a sender", from);
    sender.send_to(b"to two", at_two).await.unwrap();
    sender.send_to(b"to one", at_one).await.unwrap();
    t.note("one hears", datagram(&one).await);
    t.note("two hears", datagram(&two).await);
    t.note("one, again", soon(datagram(&one)).await);
    t.note("two, again", soon(datagram(&two)).await);
}

/// A port is taken for one family and one protocol: IPv6 and TCP have
/// the same port to give.
async fn a_port_is_taken_per_family_and_protocol(t: &mut Transcript) {
    let (_socket, addr) = bound("127.0.0.1:0").await;
    t.note("over ipv4", addr);
    t.note("over ipv6", bind((Ipv6Addr::LOCALHOST, addr.port())).await);
    let listener = net::TcpListener::bind(addr).await;
    let listener = listener.and_then(|listener| listener.local_addr());
    t.note("a tcp listener", listener);
}

/// The wildcard address of IPv6 takes a port for IPv4 as well, so the
/// wildcards of the two do not share one.
async fn the_two_wildcards_do_not_share_a_port(t: &mut Transcript) {
    let (_over_ipv6, addr) = bound("[::]:0").await;
    t.note("the wildcard of ipv6", addr);
    let wildcard = (Ipv4Addr::UNSPECIFIED, addr.port());
    t.note("that of ipv4, on its port", bind(wildcard).await);
    let (_over_ipv4, addr) = bound("0.0.0.0:0").await;
    t.note("the wildcard of ipv4", addr);
    let wildcard = (Ipv6Addr::UNSPECIFIED, addr.port());
    t.note("that of ipv6, on its port", bind(wildcard).await);
}

/// An address that no interface of the host has cannot be bound.
async fn an_address_of_no_interface_cannot_be_bound(t: &mut Transcript) {
    t.note("over ipv4", bind("192.0.2.1:0").await);
    t.note("over ipv6", bind("[2001:db8::1]:0").await);
}

/// A socket can be bound to a group address, of either family. A group of
/// IPv6 that is local to a link has to name the link, and `ff02::1` alone
/// names none.
async fn a_socket_on_a_group_address(t: &mut Transcript) {
    for group in ["224.0.0.1", "ff05::1", "ff02::1"] {
        let bound = bind((group, 0)).await;
        // Not the port: at two addresses it may be the same one.
        t.note(group, bound.map(|addr| addr.ip()));
    }
}

/// A datagram to a port that no socket is bound to is lost, and its
/// sender is not told. A socket bound there afterwards does not get it.
async fn a_datagram_to_no_one_is_lost_quietly(t: &mut Transcript) {
    let (sender, _) = bound("127.0.0.1:0").await;
    // A port that a socket had while the sender had its own, and gave up.
    let nowhere = bound("127.0.0.1:0").await.1;
    t.note("send_to", sender.send_to(b"lost", nowhere).await);
    settle().await;
    t.note("send_to, again", sender.send_to(b"lost", nowhere).await);
    t.note("the sender hears", soon(datagram(&sender)).await);
    let (late, _) = bound(nowhere).await;
    t.note("one bound there later hears", soon(datagram(&late)).await);
}

/// Port 0 is no destination: a datagram to it is refused.
async fn port_zero_is_no_destination(t: &mut Transcript) {
    let (sender, _) = bound("127.0.0.1:0").await;
    t.note("send_to", sender.send_to(b"hello", "127.0.0.1:0").await);
}

/// A datagram to an address that the host has no route to is refused. A
/// host with nothing but a loopback has a route to itself alone.
async fn an_address_with_no_route_is_no_destination(t: &mut Transcript) {
    let elsewhere = "192.0.2.1:9";
    let (at_an_address, _) = bound("127.0.0.1:0").await;
    let (at_the_wildcard, _) = bound("0.0.0.0:0").await;
    let refused = at_an_address.send_to(b"hello", elsewhere).await;
    t.note("from an address", refused);
    let refused = at_the_wildcard.send_to(b"hello", elsewhere).await;
    t.note("from the wildcard", refused);
}

/// Datagrams cross the loopback of IPv6 as they do that of IPv4.
async fn a_datagram_crosses_the_ipv6_loopback(t: &mut Transcript) {
    let (receiver, to) = bound("[::1]:0").await;
    let (sender, from) = bound("[::1]:0").await;
    t.note("the receiver", to);
    t.note("the sender", from);
    t.note("send_to", sender.send_to(b"hello", to).await);
    t.note("received", datagram(&receiver).await);
}

/// A socket does not send to an address of the other family: an IPv4 one
/// does not support it, and one bound to an IPv6 address has no way there.
async fn a_socket_does_not_send_to_the_other_family(t: &mut Transcript) {
    let (over_ipv4, at_ipv4) = bound("127.0.0.1:0").await;
    let (over_ipv6, at_ipv6) = bound("[::1]:0").await;
    t.note("ipv4 to ipv6", over_ipv4.send_to(b"hello", at_ipv6).await);
    t.note("ipv6 to ipv4", over_ipv6.send_to(b"hello", at_ipv4).await);
}

/// A socket bound to the wildcard address says so. It is reached at the
/// loopback, and what it sends there comes from the loopback.
async fn a_wildcard_socket_is_reached_at_the_loopback(t: &mut Transcript) {
    reach_a_wildcard_socket(t, "0.0.0.0", "127.0.0.1").await
}

/// The wildcard address of IPv6 is to `::1` what that of IPv4 is to
/// `127.0.0.1`.
async fn an_ipv6_wildcard_socket_is_reached_at_the_loopback(t: &mut Transcript) {
    reach_a_wildcard_socket(t, "::", "::1").await
}

/// A socket on the wildcard address of IPv6 hears IPv4 as well, from an
/// address mapped into IPv6, and what it sends there goes over IPv4.
async fn the_ipv6_wildcard_hears_ipv4_too(t: &mut Transcript) {
    let (wildcard, addr) = bound("[::]:0").await;
    t.note("bound", addr);
    let (peer, peer_addr) = bound("127.0.0.1:0").await;
    t.note("an ipv4 peer", peer_addr);
    let loopback = (Ipv4Addr::LOCALHOST, addr.port());
    t.note("the peer sends", peer.send_to(b"ping", loopback).await);
    t.note("received", soon(datagram(&wildcard)).await);
    let mapped = (Ipv4Addr::LOCALHOST.to_ipv6_mapped(), peer_addr.port());
    t.note("the answer", wildcard.send_to(b"pong", mapped).await);
    t.note("the peer receives", soon(datagram(&peer)).await);
}

/// The wildcard address is a destination as well: Linux takes it for the
/// host itself, and the datagram reaches the socket bound to the port.
async fn a_datagram_to_the_wildcard_address_stays_on_the_host(t: &mut Transcript) {
    let (receiver, to) = bound("0.0.0.0:0").await;
    t.note("the receiver", to);
    let (at_an_address, from) = bound("127.0.0.1:0").await;
    t.note("a sender at an address", from);
    t.note("send_to", at_an_address.send_to(b"hello", to).await);
    t.note("received", soon(datagram(&receiver)).await);
    let (at_the_wildcard, from) = bound("0.0.0.0:0").await;
    t.note("a sender at the wildcard", from);
    t.note("send_to", at_the_wildcard.send_to(b"hello", to).await);
    t.note("received", soon(datagram(&receiver)).await);
}

/// A socket may send to itself.
async fn a_socket_hears_itself(t: &mut Transcript) {
    let (socket, addr) = bound("127.0.0.1:0").await;
    t.note("bound", addr);
    t.note("send_to", socket.send_to(b"hello", addr).await);
    t.note("received", datagram(&socket).await);
}

cases!(
    a_datagram_arrives_with_the_address_of_its_sender,
    datagrams_keep_their_boundaries,
    datagrams_arrive_in_the_order_sent,
    a_datagram_longer_than_the_buffer_is_cut,
    an_empty_datagram_is_a_datagram,
    recv_from_waits_for_a_datagram,
    a_receive_that_gave_up_loses_nothing,
    a_datagram_outlives_its_sender,
    the_largest_ipv4_datagram_crosses,
    the_largest_ipv6_datagram_crosses,
    several_senders_reach_one_socket,
    a_port_in_use_refuses_a_second_socket,
    a_wildcard_and_an_address_do_not_share_a_port,
    two_loopback_addresses_share_a_port,
    a_port_is_taken_per_family_and_protocol,
    the_two_wildcards_do_not_share_a_port,
    an_address_of_no_interface_cannot_be_bound,
    a_socket_on_a_group_address,
    a_datagram_to_no_one_is_lost_quietly,
    port_zero_is_no_destination,
    an_address_with_no_route_is_no_destination,
    a_datagram_crosses_the_ipv6_loopback,
    a_socket_does_not_send_to_the_other_family,
    a_wildcard_socket_is_reached_at_the_loopback,
    an_ipv6_wildcard_socket_is_reached_at_the_loopback,
    the_ipv6_wildcard_hears_ipv4_too,
    a_datagram_to_the_wildcard_address_stays_on_the_host,
    a_socket_hears_itself,
);
