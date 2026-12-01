use super::*;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::task::Poll;

/// A group of each family that the system has no use of its own for.
const GROUP: Ipv4Addr = Ipv4Addr::new(239, 1, 2, 3);
const GROUP6: Ipv6Addr = Ipv6Addr::new(0xff05, 0, 0, 0, 0, 0, 0, 0x1234);

/// The loopback, as each family names an interface: IPv4 by an address
/// of it, IPv6 by its index.
const LO: Ipv4Addr = Ipv4Addr::LOCALHOST;
const LO6: u32 = 1;

/// The address of a host: no group, and not an address of this host.
const ELSEWHERE: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

/// A port to send to: nothing is bound to it.
const DISCARD: u16 = 9;

async fn v4() -> net::UdpSocket {
    net::UdpSocket::bind("127.0.0.1:0").await.unwrap()
}

async fn v6() -> net::UdpSocket {
    net::UdpSocket::bind("[::1]:0").await.unwrap()
}

/// A socket on the wildcard address, which is where a broadcast and a
/// group are heard, and its port.
async fn any() -> (net::UdpSocket, u16) {
    let socket = net::UdpSocket::bind("0.0.0.0:0").await.unwrap();
    let port = socket.local_addr().unwrap().port();
    (socket, port)
}

/// The datagram that `socket` receives and who sent it, if one comes soon.
async fn heard(socket: &net::UdpSocket) -> Poll<io::Result<(Bytes<Vec<u8>>, SocketAddr)>> {
    let mut buf = [0; 16];
    let received = soon(socket.recv_from(&mut buf)).await;
    received.map_ok(|(n, from)| (Bytes(buf[..n].to_vec()), from))
}

/// A new socket has the broadcast flag off, and the flag reads back as it
/// was last set.
async fn broadcast_is_off_until_it_is_set(t: &mut Transcript) {
    let socket = v4().await;
    t.note("a new socket", socket.broadcast());
    t.note("set it", socket.set_broadcast(true));
    t.note("then", socket.broadcast());
    t.note("clear it", socket.set_broadcast(false));
    t.note("then", socket.broadcast());
}

/// The TTL of a new socket is the default of the system, 64, until it is
/// set.
async fn ttl_is_the_default_until_it_is_set(t: &mut Transcript) {
    let socket = v4().await;
    t.note("a new socket", socket.ttl());
    t.note("set to 1", socket.set_ttl(1));
    t.note("then", socket.ttl());
    t.note("set to 255", socket.set_ttl(255));
    t.note("then", socket.ttl());
}

/// A TTL is 1 to 255: Linux refuses 0 and 256, and keeps the TTL it had.
async fn a_ttl_out_of_range_is_refused(t: &mut Transcript) {
    let socket = v4().await;
    t.note("set to 7", socket.set_ttl(7));
    t.note("set to 0", socket.set_ttl(0));
    t.note("set to 256", socket.set_ttl(256));
    t.note("then", socket.ttl());
}

/// Linux reads `u32::MAX` as -1, and that alone asks for the default
/// again.
async fn a_ttl_of_minus_one_is_the_default_again(t: &mut Transcript) {
    let socket = v4().await;
    t.note("set to 7", socket.set_ttl(7));
    t.note("set to u32::MAX", socket.set_ttl(u32::MAX));
    t.note("then", socket.ttl());
    t.note("set to one less", socket.set_ttl(u32::MAX - 1));
}

/// The flag that loops what a socket sends to a group back to its own
/// host is on for a new socket, and reads back as it was last set.
async fn multicast_loop_v4_is_on_until_it_is_cleared(t: &mut Transcript) {
    let socket = v4().await;
    t.note("a new socket", socket.multicast_loop_v4());
    t.note("clear it", socket.set_multicast_loop_v4(false));
    t.note("then", socket.multicast_loop_v4());
    t.note("set it", socket.set_multicast_loop_v4(true));
    t.note("then", socket.multicast_loop_v4());
}

/// What is sent to a group has a TTL of its own: 1 until it is set, and
/// then anything from 0 to 255.
async fn multicast_ttl_v4_is_one_until_it_is_set(t: &mut Transcript) {
    let socket = v4().await;
    t.note("a new socket", socket.multicast_ttl_v4());
    t.note("set to 0", socket.set_multicast_ttl_v4(0));
    t.note("then", socket.multicast_ttl_v4());
    t.note("set to 255", socket.set_multicast_ttl_v4(255));
    t.note("then", socket.multicast_ttl_v4());
    t.note("set to 256", socket.set_multicast_ttl_v4(256));
    t.note("then", socket.multicast_ttl_v4());
}

/// Linux reads `u32::MAX` as -1, and that alone asks for the default
/// again, which is 1.
async fn a_multicast_ttl_of_minus_one_is_one_again(t: &mut Transcript) {
    let socket = v4().await;
    t.note("set to 7", socket.set_multicast_ttl_v4(7));
    t.note("set to u32::MAX", socket.set_multicast_ttl_v4(u32::MAX));
    t.note("then", socket.multicast_ttl_v4());
    t.note("set to one less", socket.set_multicast_ttl_v4(u32::MAX - 1));
}

/// An IPv6 socket has a loop flag of its own for the groups of IPv6: on
/// for a new socket, and read back as it was last set.
async fn multicast_loop_v6_is_on_until_it_is_cleared(t: &mut Transcript) {
    let socket = v6().await;
    t.note("a new socket", socket.multicast_loop_v6());
    t.note("clear it", socket.set_multicast_loop_v6(false));
    t.note("then", socket.multicast_loop_v6());
    t.note("set it", socket.set_multicast_loop_v6(true));
    t.note("then", socket.multicast_loop_v6());
}

/// An IPv4 socket has no options of IPv6. Linux has none to get, and
/// knows no such protocol to set one of, or to join a group of.
async fn an_ipv4_socket_has_no_ipv6_options(t: &mut Transcript) {
    let socket = v4().await;
    t.note("its multicast loop", socket.multicast_loop_v6());
    t.note("set it", socket.set_multicast_loop_v6(false));
    t.note("join a group", socket.join_multicast_v6(&GROUP6, LO6));
    t.note("leave it", socket.leave_multicast_v6(&GROUP6, LO6));
}

/// An IPv6 socket of Linux speaks IPv4 as well: it has the options of
/// IPv4, and joins its groups.
async fn an_ipv6_socket_has_the_ipv4_options_too(t: &mut Transcript) {
    let socket = v6().await;
    t.note("its ttl", socket.ttl());
    t.note("its multicast ttl", socket.multicast_ttl_v4());
    t.note("its multicast loop", socket.multicast_loop_v4());
    t.note("join a group", socket.join_multicast_v4(GROUP, LO));
    t.note("leave it", socket.leave_multicast_v4(GROUP, LO));
}

/// A datagram to the broadcast address is denied to a socket that was
/// not told it may broadcast. With the flag it goes out, and a socket on
/// the wildcard address hears it.
async fn a_broadcast_needs_the_flag(t: &mut Transcript) {
    let (socket, (listener, port)) = (v4().await, any().await);
    let everyone = (Ipv4Addr::BROADCAST, port);
    let send = |datagram: &'static [u8]| socket.send_to(datagram, everyone);
    t.note("without the flag", send(b"denied").await);
    socket.set_broadcast(true).unwrap();
    t.note("with it", send(b"hello").await);
    socket.set_broadcast(false).unwrap();
    t.note("without it again", send(b"denied").await);
    t.note("heard on the wildcard address", heard(&listener).await);
    t.note("and again", heard(&listener).await);
}

/// Connecting to the broadcast address is denied in the same way, and
/// leaves the socket with no peer.
async fn connecting_to_the_broadcast_address_needs_the_flag(t: &mut Transcript) {
    let socket = v4().await;
    let everyone = (Ipv4Addr::BROADCAST, DISCARD);
    t.note("without the flag", socket.connect(everyone).await);
    t.note("the peer", socket.peer_addr());
    socket.set_broadcast(true).unwrap();
    t.note("with it", socket.connect(everyone).await);
    t.note("the peer", socket.peer_addr());
}

/// A loopback alone is no route to the broadcast address or to a group
/// for a socket bound to no address: no network is reached, flag or not.
async fn the_wildcard_address_has_no_route_to_broadcast_or_a_group(t: &mut Transcript) {
    let (socket, _) = any().await;
    let send = |to| socket.send_to(b"hello", to);
    let everyone = (Ipv4Addr::BROADCAST, DISCARD);
    t.note("a broadcast, without the flag", send(everyone).await);
    socket.set_broadcast(true).unwrap();
    t.note("a broadcast, with it", send(everyone).await);
    t.note("to a group", send((GROUP, DISCARD)).await);
}

/// The network of the loopback has a broadcast address of its own, the
/// last one in it, and that takes the flag as well.
async fn the_broadcast_address_of_the_loopback_needs_the_flag(t: &mut Transcript) {
    let socket = v4().await;
    let network = (Ipv4Addr::new(127, 255, 255, 255), DISCARD);
    t.note("without the flag", socket.send_to(b"hello", network).await);
    socket.set_broadcast(true).unwrap();
    t.note("with it", socket.send_to(b"hello", network).await);
}

/// A group is joined once and left once. Either one again is an error of
/// its own.
async fn a_group_is_joined_once_and_left_once(t: &mut Transcript) {
    let socket = v4().await;
    let join = || socket.join_multicast_v4(GROUP, LO);
    let leave = || socket.leave_multicast_v4(GROUP, LO);
    t.note("leave, before joining", leave());
    t.note("join", join());
    t.note("join again", join());
    t.note("leave", leave());
    t.note("leave again", leave());
}

/// All of 127.0.0.0/8 is the loopback's, and any address in it names that
/// interface: a group joined by one address is joined already by another,
/// and is left by a third.
async fn any_address_of_the_loopback_names_it(t: &mut Transcript) {
    let socket = v4().await;
    let lo = |last| Ipv4Addr::new(127, 0, 0, last);
    let join = |last| socket.join_multicast_v4(GROUP, lo(last));
    let leave = |last| socket.leave_multicast_v4(GROUP, lo(last));
    t.note("join by 127.0.0.1", join(1));
    t.note("join by 127.0.0.2", join(2));
    t.note("leave by 127.0.0.3", leave(3));
    t.note("leave by 127.0.0.1", leave(1));
}

/// A socket on the wildcard address hears what is sent to a group from
/// when it joins the group until it leaves it, and nothing of what was
/// sent before.
async fn a_member_hears_its_group_until_it_leaves(t: &mut Transcript) {
    let ((member, port), sender) = (any().await, v4().await);
    let send = |datagram: &'static [u8]| sender.send_to(datagram, (GROUP, port));
    t.note("send, before it joins", send(b"early").await);
    t.note("heard", heard(&member).await);
    member.join_multicast_v4(GROUP, LO).unwrap();
    t.note("send, to a member", send(b"hello").await);
    t.note("heard", heard(&member).await);
    member.leave_multicast_v4(GROUP, LO).unwrap();
    t.note("send, after it left", send(b"late").await);
    t.note("heard", heard(&member).await);
}

/// Linux settles who hears a datagram to a group as it is sent: a socket
/// that joins right after does not hear it, and one that leaves right
/// after still does.
async fn membership_counts_when_a_datagram_is_sent(t: &mut Transcript) {
    let ((member, port), sender) = (any().await, v4().await);
    let send = |datagram: &'static [u8]| sender.send_to(datagram, (GROUP, port));
    send(b"early").await.unwrap();
    member.join_multicast_v4(GROUP, LO).unwrap();
    t.note("sent just before it joined", heard(&member).await);
    send(b"hello").await.unwrap();
    member.leave_multicast_v4(GROUP, LO).unwrap();
    t.note("sent just before it left", heard(&member).await);
}

/// What a socket sends to a group by the loopback is heard there with the
/// loop flag cleared and a TTL of 0: Linux takes neither into account on
/// an interface that loops everything back.
async fn the_loopback_delivers_whatever_the_loop_and_ttl_say(t: &mut Transcript) {
    let ((member, port), sender) = (any().await, v4().await);
    let send = |datagram: &'static [u8]| sender.send_to(datagram, (GROUP, port));
    member.join_multicast_v4(GROUP, LO).unwrap();
    sender.set_multicast_loop_v4(false).unwrap();
    t.note("send, with the loop cleared", send(b"one").await);
    t.note("heard", heard(&member).await);
    sender.set_multicast_ttl_v4(0).unwrap();
    t.note("send, with a TTL of 0 as well", send(b"two").await);
    t.note("heard", heard(&member).await);
}

/// With no interface named, Linux joins and leaves on the one that the
/// route to the group leaves by, and a loopback alone is no such route.
async fn a_group_has_no_default_interface(t: &mut Transcript) {
    let (socket, member) = (v4().await, v4().await);
    let any = Ipv4Addr::UNSPECIFIED;
    let left = socket.leave_multicast_v4(GROUP, any);
    t.note("leave, before joining", left);
    t.note("join", socket.join_multicast_v4(GROUP, any));
    member.join_multicast_v4(GROUP, LO).unwrap();
    let left = member.leave_multicast_v4(GROUP, any);
    t.note("leave, joined on the loopback", left);
}

/// An address that is not multicast is no group to join. Linux does not
/// look at it when leaving: the socket is just not a member.
async fn a_group_address_that_is_not_multicast(t: &mut Transcript) {
    let socket = v4().await;
    t.note("join", socket.join_multicast_v4(ELSEWHERE, LO));
    t.note("leave", socket.leave_multicast_v4(ELSEWHERE, LO));
}

/// An address that the host does not have names no interface: there is
/// no such device to join on, and no membership there to leave.
async fn an_interface_address_that_does_not_exist(t: &mut Transcript) {
    let socket = v4().await;
    t.note("join there", socket.join_multicast_v4(GROUP, ELSEWHERE));
    t.note("leave there", socket.leave_multicast_v4(GROUP, ELSEWHERE));
    t.note("join on the loopback", socket.join_multicast_v4(GROUP, LO));
    t.note("leave there", socket.leave_multicast_v4(GROUP, ELSEWHERE));
    let left = socket.leave_multicast_v4(GROUP, LO);
    t.note("leave on the loopback", left);
}

/// Linux lets a socket be in twenty groups, unless the system is set
/// otherwise, and has no room for one more.
async fn a_socket_joins_twenty_groups_and_no_more(t: &mut Transcript) {
    let socket = v4().await;
    let mut groups = (1..).map(|last| Ipv4Addr::new(239, 1, 2, last));
    let join = |group| socket.join_multicast_v4(group, LO);
    let joined = groups.by_ref().take(20).all(|group| join(group).is_ok());
    t.note("twenty groups are joined", joined);
    t.note("one more", join(groups.next().unwrap()));
}

/// An IPv6 group is joined on an interface by its index, once, and left
/// once.
async fn an_ipv6_group_is_joined_once_and_left_once(t: &mut Transcript) {
    let socket = v6().await;
    let join = || socket.join_multicast_v6(&GROUP6, LO6);
    let leave = || socket.leave_multicast_v6(&GROUP6, LO6);
    t.note("leave, before joining", leave());
    t.note("join", join());
    t.note("join again", join());
    t.note("leave", leave());
    t.note("leave again", leave());
}

/// A loopback alone is no route to a group of IPv6. So Linux finds no
/// interface to join one on when index 0 leaves it the choice, and no way
/// to send to one, even from `::1`.
async fn a_loopback_alone_is_no_route_to_an_ipv6_group(t: &mut Transcript) {
    let socket = v6().await;
    t.note("join on 0", socket.join_multicast_v6(&GROUP6, 0));
    let sent = socket.send_to(b"hello", (GROUP6, DISCARD)).await;
    t.note("send to the group", sent);
}

/// Index 0 stands for whichever interface a group is joined on. A group
/// that is not joined is not left there; one that is joined cannot be
/// joined there once more, and is left there.
async fn interface_zero_is_any_interface_of_an_ipv6_group(t: &mut Transcript) {
    let socket = v6().await;
    let left = socket.leave_multicast_v6(&GROUP6, 0);
    t.note("leave on 0, before joining", left);
    let joined = socket.join_multicast_v6(&GROUP6, LO6);
    t.note("join on the loopback", joined);
    t.note("join on 0", socket.join_multicast_v6(&GROUP6, 0));
    t.note("leave on 0", socket.leave_multicast_v6(&GROUP6, 0));
    let left = socket.leave_multicast_v6(&GROUP6, LO6);
    t.note("leave on the loopback", left);
}

/// An address that is not multicast is no group, to join or to leave.
async fn an_ipv6_group_address_that_is_not_multicast(t: &mut Transcript) {
    let socket = v6().await;
    let host = Ipv6Addr::LOCALHOST;
    t.note("join", socket.join_multicast_v6(&host, LO6));
    t.note("leave", socket.leave_multicast_v6(&host, LO6));
}

/// An index that no interface has: there is no such device to join on,
/// and no membership there to leave.
async fn an_interface_index_that_does_not_exist(t: &mut Transcript) {
    let socket = v6().await;
    let nowhere = 4096;
    t.note("join there", socket.join_multicast_v6(&GROUP6, nowhere));
    t.note("leave there", socket.leave_multicast_v6(&GROUP6, nowhere));
    let joined = socket.join_multicast_v6(&GROUP6, LO6);
    t.note("join on the loopback", joined);
    t.note("leave there", socket.leave_multicast_v6(&GROUP6, nowhere));
    let left = socket.leave_multicast_v6(&GROUP6, LO6);
    t.note("leave on the loopback", left);
}

/// The loopback is the one interface there is: its index is 1, and there
/// is no 2. That takes a machine where a new network namespace has a
/// loopback and nothing else. With a tunnel module loaded (`ipip`, `sit`,
/// `ip_gre`, `ip6_tunnel`) and `net.core.fb_tunnels_only_for_init_net`
/// at 0, Linux puts a device of that tunnel into every namespace, at
/// index 2, and the real arm joins on it.
async fn the_loopback_is_the_only_interface(t: &mut Transcript) {
    let socket = v6().await;
    t.note("join on 2", socket.join_multicast_v6(&GROUP6, 2));
}

cases!(
    broadcast_is_off_until_it_is_set,
    ttl_is_the_default_until_it_is_set,
    a_ttl_out_of_range_is_refused,
    a_ttl_of_minus_one_is_the_default_again,
    multicast_loop_v4_is_on_until_it_is_cleared,
    multicast_ttl_v4_is_one_until_it_is_set,
    a_multicast_ttl_of_minus_one_is_one_again,
    multicast_loop_v6_is_on_until_it_is_cleared,
    an_ipv4_socket_has_no_ipv6_options,
    an_ipv6_socket_has_the_ipv4_options_too,
    a_broadcast_needs_the_flag,
    connecting_to_the_broadcast_address_needs_the_flag,
    the_wildcard_address_has_no_route_to_broadcast_or_a_group,
    the_broadcast_address_of_the_loopback_needs_the_flag,
    a_group_is_joined_once_and_left_once,
    any_address_of_the_loopback_names_it,
    a_member_hears_its_group_until_it_leaves,
    membership_counts_when_a_datagram_is_sent,
    the_loopback_delivers_whatever_the_loop_and_ttl_say,
    a_group_has_no_default_interface,
    a_group_address_that_is_not_multicast,
    an_interface_address_that_does_not_exist,
    a_socket_joins_twenty_groups_and_no_more,
    an_ipv6_group_is_joined_once_and_left_once,
    a_loopback_alone_is_no_route_to_an_ipv6_group,
    interface_zero_is_any_interface_of_an_ipv6_group,
    an_ipv6_group_address_that_is_not_multicast,
    an_interface_index_that_does_not_exist,
    the_loopback_is_the_only_interface,
);
