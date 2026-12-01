use super::net::{TcpListener, TcpSocket, TcpStream};
use super::*;
use std::future::Future;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::task::Poll;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// Port 0 of the loopback: the system picks the port.
fn loopback() -> SocketAddr {
    (Ipv4Addr::LOCALHOST, 0).into()
}

/// The same, of IPv6.
fn loopback_v6() -> SocketAddr {
    (Ipv6Addr::LOCALHOST, 0).into()
}

/// A socket that set `SO_REUSEADDR`.
fn reusing() -> TcpSocket {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_reuseaddr(true).unwrap();
    socket
}

/// A socket that set `SO_REUSEPORT`.
fn sharing() -> TcpSocket {
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_reuseport(true).unwrap();
    socket
}

/// A listener on the loopback, and its address.
async fn a_listener() -> (TcpListener, SocketAddr) {
    let listener = TcpListener::bind(loopback()).await.unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, addr)
}

/// `socket` as a listener on the loopback, and its address.
fn listener_of(socket: TcpSocket) -> (TcpListener, SocketAddr) {
    socket.bind(loopback()).unwrap();
    let listener = socket.listen(8).unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, addr)
}

/// The connection that `connecting` makes to `listener`: the end that
/// connected, the end that was accepted, and who the listener says that is.
async fn ends<F>(connecting: F, listener: &TcpListener) -> (TcpStream, TcpStream, SocketAddr)
where
    F: Future<Output = io::Result<TcpStream>>,
{
    let (connected, accepted) = tokio::join!(connecting, listener.accept());
    let (accepted, peer) = accepted.unwrap();
    (connected.unwrap(), accepted, peer)
}

/// A connection that `socket` accepted as a listener, which is gone: where
/// it listened, the end that connected and the end it accepted.
async fn accepted_by(socket: TcpSocket) -> (SocketAddr, TcpStream, TcpStream) {
    let (listener, addr) = listener_of(socket);
    let (client, server, _) = ends(TcpStream::connect(addr), &listener).await;
    drop(listener);
    settle().await;
    (addr, client, server)
}

/// A new socket has no address: it tells the wildcard and port 0, until it
/// binds.
async fn a_socket_has_no_address_until_it_binds(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    t.note("a new socket", socket.local_addr());
    t.note("bind", socket.bind(loopback()));
    t.note("once bound", socket.local_addr());
}

/// A socket binds once. A second `bind` is invalid, and leaves the first.
async fn a_socket_binds_once(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    t.note("bind", socket.bind(loopback()));
    t.note("the address", socket.local_addr());
    t.note("bind again", socket.bind(loopback()));
    t.note("the address after", socket.local_addr());
}

/// A socket takes an address of its own family only. An IPv4 socket says it
/// has no such family, an IPv6 socket that the address, too short, is invalid.
async fn a_socket_keeps_to_its_family(t: &mut Transcript) {
    let (_listener, v4) = a_listener().await;
    let listener = TcpListener::bind(loopback_v6()).await.unwrap();
    let v6 = listener.local_addr().unwrap();
    let (four, six) = (TcpSocket::new_v4().unwrap(), TcpSocket::new_v6().unwrap());
    t.note("IPv4 binds IPv6", four.bind(loopback_v6()));
    t.note("IPv6 binds IPv4", six.bind(loopback()));
    t.note("IPv4 connects to IPv6", four.connect(v6).await.map(drop));
    t.note("IPv6 connects to IPv4", six.connect(v4).await.map(drop));
}

/// An address that the host does not have cannot be bound. The socket is as
/// it was, and binds another.
async fn binding_an_address_the_host_does_not_have(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    t.note("bind", socket.bind(([192, 0, 2, 1], 0).into()));
    t.note("the address", socket.local_addr());
    t.note("bind the loopback", socket.bind(loopback()));
    t.note("the address after", socket.local_addr());
}

/// A socket that bound listens there: the listener has its address, and
/// accepts what connects to it.
async fn a_bound_socket_listens_where_it_bound(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind(loopback()).unwrap();
    t.note("the socket", socket.local_addr());
    let listener = socket.listen(8).unwrap();
    let addr = listener.local_addr().unwrap();
    t.note("the listener", addr);
    let (client, server, peer) = ends(TcpStream::connect(addr), &listener).await;
    t.note("the client, of itself", client.local_addr());
    t.note("the server, of itself", server.local_addr());
    t.note("the listener, of who it accepted", peer);
}

/// A socket that never bound listens all the same: Linux binds it then, to a
/// port of its choosing on every address.
async fn a_socket_that_never_bound_listens(t: &mut Transcript) {
    let listener = TcpSocket::new_v4().unwrap().listen(8);
    t.note("listen", listener.as_ref().map(drop));
    let listener = listener.unwrap();
    let addr = listener.local_addr().unwrap();
    t.note("the listener", addr);
    let reached = SocketAddr::from((Ipv4Addr::LOCALHOST, addr.port()));
    let (_client, server, _) = ends(TcpStream::connect(reached), &listener).await;
    t.note("the server, of itself", server.local_addr());
}

/// Connections are made before anyone accepts them: they wait in the backlog,
/// and are accepted in the order they were made.
async fn connections_wait_in_the_backlog(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind(loopback()).unwrap();
    let listener = socket.listen(8).unwrap();
    let addr = listener.local_addr().unwrap();
    let (mut clients, mut accepted) = (Vec::new(), Vec::new());
    for _ in 0..3 {
        clients.push(TcpStream::connect(addr).await.unwrap());
        // A connect is done when the client hears back. The listener has the
        // connection a moment later, when the client's answer arrives.
        settle().await;
    }
    let connected: Vec<_> = clients.iter().map(|client| client.local_addr()).collect();
    t.note("connected", connected);
    for _ in 0..3 {
        accepted.push(listener.accept().await.map(|(_, peer)| peer));
    }
    t.note("accepted", accepted);
}

/// Linux queues one connection more than the backlog it was asked for: with a
/// backlog of 1, two connect before either is accepted.
async fn a_backlog_of_one_holds_two_connections(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind(loopback()).unwrap();
    let listener = socket.listen(1).unwrap();
    let addr = listener.local_addr().unwrap();
    let first = TcpStream::connect(addr).await;
    t.note("the first connects", first.as_ref().map(drop));
    let second = TcpStream::connect(addr).await;
    t.note("the second connects", second.as_ref().map(drop));
    t.note("an accept", listener.accept().await.map(drop));
    t.note("another accept", listener.accept().await.map(drop));
}

/// A socket that never bound connects from a port that the system picks.
async fn a_socket_that_never_bound_connects(t: &mut Transcript) {
    let (listener, addr) = a_listener().await;
    t.note("the listener", addr);
    let socket = TcpSocket::new_v4().unwrap();
    let (stream, _server, peer) = ends(socket.connect(addr), &listener).await;
    t.note("the stream, of itself", stream.local_addr());
    t.note("the stream, of its peer", stream.peer_addr());
    t.note("the listener, of who it accepted", peer);
}

/// A socket that bound connects from there: its peer sees the address and the
/// port it bound, not the ones the system would have picked.
async fn a_bound_socket_connects_from_where_it_bound(t: &mut Transcript) {
    // The port of the listener stays out of the transcript. The socket binds
    // another address, where the system is free to pick the same number.
    let (listener, addr) = a_listener().await;
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind(([127, 0, 0, 2], 0).into()).unwrap();
    t.note("the socket", socket.local_addr());
    let (stream, _server, peer) = ends(socket.connect(addr), &listener).await;
    t.note("the stream, of itself", stream.local_addr());
    t.note("the listener, of who it accepted", peer);
}

/// A socket bound to every address connects from the one that reaches its
/// peer, and keeps its port.
async fn a_socket_bound_to_every_address_connects_from_one(t: &mut Transcript) {
    let (listener, addr) = a_listener().await;
    let socket = TcpSocket::new_v4().unwrap();
    socket.bind((Ipv4Addr::UNSPECIFIED, 0).into()).unwrap();
    t.note("the socket", socket.local_addr());
    let (stream, _server, peer) = ends(socket.connect(addr), &listener).await;
    t.note("the stream, of itself", stream.local_addr());
    t.note("the listener, of who it accepted", peer);
}

/// A socket that connects and a socket that listens make a connection like
/// any other: bytes cross it both ways.
async fn bytes_cross_a_connection_made_by_sockets(t: &mut Transcript) {
    let (listener, addr) = listener_of(TcpSocket::new_v4().unwrap());
    let socket = TcpSocket::new_v4().unwrap();
    let (mut stream, mut server, _) = ends(socket.connect(addr), &listener).await;
    let mut buf = [0; 4];
    t.note("the stream writes", stream.write_all(b"ping").await);
    let read = server.read_exact(&mut buf).await;
    t.note("the server reads", read.map(|_| Bytes(buf)));
    t.note("the server writes", server.write_all(b"pong").await);
    let read = stream.read_exact(&mut buf).await;
    t.note("the stream reads", read.map(|_| Bytes(buf)));
}

/// A socket that bound and does not listen refuses a connection, as does a
/// port that nothing has.
async fn nobody_listening_refuses_a_socket(t: &mut Transcript) {
    let bound = TcpSocket::new_v4().unwrap();
    bound.bind(loopback()).unwrap();
    let silent = bound.local_addr().unwrap();
    let connected = TcpSocket::new_v4().unwrap().connect(silent).await;
    t.note("to a socket that only bound", connected.map(drop));
    let unused = unused_addr().await;
    let connected = TcpSocket::new_v4().unwrap().connect(unused).await;
    t.note("to a port that nothing has", connected.map(drop));
}

/// No route leads beyond a host that has only a loopback, whether the socket
/// bound an address of it or not.
async fn no_route_leads_a_socket_beyond_the_host(t: &mut Transcript) {
    let beyond = SocketAddr::from(([192, 0, 2, 1], 80));
    let connected = TcpSocket::new_v4().unwrap().connect(beyond).await;
    t.note("a socket that never bound", connected.map(drop));
    let bound = TcpSocket::new_v4().unwrap();
    bound.bind(loopback()).unwrap();
    let connected = bound.connect(beyond).await;
    t.note("a socket bound to the loopback", connected.map(drop));
}

/// An IPv6 socket has the wildcard for an address until it binds, listens
/// where it bound, and connects from a port that the system picks.
async fn an_ipv6_socket_binds_listens_and_connects(t: &mut Transcript) {
    let socket = TcpSocket::new_v6().unwrap();
    t.note("a new socket", socket.local_addr());
    t.note("bind", socket.bind(loopback_v6()));
    t.note("once bound", socket.local_addr());
    let listener = socket.listen(8).unwrap();
    let addr = listener.local_addr().unwrap();
    let client = TcpSocket::new_v6().unwrap();
    let (stream, _server, peer) = ends(client.connect(addr), &listener).await;
    t.note("the stream, of itself", stream.local_addr());
    t.note("the stream, of its peer", stream.peer_addr());
    t.note("the listener, of who it accepted", peer);
}

/// What a socket bound is in use until the socket is dropped: the address
/// itself, and its port on every address, but not its port on another address.
async fn binding_an_address_in_use(t: &mut Transcript) {
    let holder = TcpSocket::new_v4().unwrap();
    holder.bind(loopback()).unwrap();
    let port = holder.local_addr().unwrap().port();
    let bind = |ip: [u8; 4]| TcpSocket::new_v4().unwrap().bind((ip, port).into());
    let (same, every, other) = ([127, 0, 0, 1], [0, 0, 0, 0], [127, 0, 0, 2]);
    t.note("the same address", bind(same));
    t.note("its port on every address", bind(every));
    t.note("its port on another address", bind(other));
    drop(holder);
    t.note("the same address, once the socket is dropped", bind(same));
}

/// Two sockets bind one address when both set `SO_REUSEADDR` and neither
/// listens. Set on one of them alone, the address is in use.
async fn reuseaddr_on_both_sockets_shares_an_address(t: &mut Transcript) {
    let (first, plain) = (reusing(), TcpSocket::new_v4().unwrap());
    first.bind(loopback()).unwrap();
    plain.bind(loopback()).unwrap();
    let (shared, taken) = (first.local_addr().unwrap(), plain.local_addr().unwrap());
    let second = reusing();
    t.note("set on both", second.bind(shared));
    let both = [first.local_addr(), second.local_addr()];
    t.note("where the two are", both);
    let third = TcpSocket::new_v4().unwrap();
    t.note("set on the first alone", third.bind(shared));
    t.note("set on the second alone", reusing().bind(taken));
}

/// Of the sockets that `SO_REUSEADDR` put on one address, one listens. To the
/// next, `listen` says the address is in use, and so does `bind` from then on.
async fn with_reuseaddr_only_one_socket_listens(t: &mut Transcript) {
    let (first, second) = (reusing(), reusing());
    first.bind(loopback()).unwrap();
    let addr = first.local_addr().unwrap();
    t.note("the second binds", second.bind(addr));
    let listener = first.listen(8);
    t.note("the first listens", listener.as_ref().map(drop));
    t.note("the second listens", second.listen(8).map(drop));
    t.note("a third binds", reusing().bind(addr));
}

/// Sockets on one port connect to different peers. To the same peer, the next
/// has no address: its connection would be the one there is.
async fn sockets_on_one_port_connect_to_different_peers(t: &mut Transcript) {
    let (_one, one) = a_listener().await;
    let (_other, other) = a_listener().await;
    let (first, second, third) = (reusing(), reusing(), reusing());
    first.bind(loopback()).unwrap();
    let shared = first.local_addr().unwrap();
    let bound = [second.bind(shared), third.bind(shared)];
    t.note("the others bind the port of the first", bound);
    let first = first.connect(one).await;
    t.note("the first, to a listener", first.as_ref().map(drop));
    let second = second.connect(other).await;
    t.note("the second, to another", second.as_ref().map(drop));
    let third = third.connect(one).await;
    t.note("the third, to the listener of the first", third.map(drop));
}

/// The address of a listener stays in use after it, while a connection it
/// accepted is open. `SO_REUSEADDR` binds it, if the listener had set it too.
async fn an_open_connection_keeps_the_address_of_its_listener(t: &mut Transcript) {
    let (addr, _client, _server) = accepted_by(reusing()).await;
    t.note("a socket binds it", TcpSocket::new_v4().unwrap().bind(addr));
    let socket = reusing();
    t.note("one that set reuseaddr binds it", socket.bind(addr));
    t.note("and listens", socket.listen(8).map(drop));
    let (addr, _client, _server) = accepted_by(TcpSocket::new_v4().unwrap()).await;
    let bound = reusing().bind(addr);
    t.note("one that set reuseaddr, when the listener had not", bound);
}

/// The end that closes a connection first keeps its address for a while, in
/// TIME_WAIT: `SO_REUSEADDR` binds it, as its listener had set it too. The
/// end that closes last keeps nothing.
async fn the_end_that_closes_first_keeps_its_address_for_a_while(t: &mut Transcript) {
    let (addr, client, server) = accepted_by(reusing()).await;
    drop(server);
    settle().await;
    drop(client);
    settle().await;
    t.note("a socket binds it", TcpSocket::new_v4().unwrap().bind(addr));
    let socket = reusing();
    t.note("one that set reuseaddr binds it", socket.bind(addr));
    t.note("and listens", socket.listen(8).map(drop));
    let (addr, client, server) = accepted_by(reusing()).await;
    drop(client);
    settle().await;
    drop(server);
    settle().await;
    let bound = TcpSocket::new_v4().unwrap().bind(addr);
    t.note("a socket binds it, when the peer closed first", bound);
}

/// Two sockets bind one address when both set `SO_REUSEPORT`. Set on one of
/// them alone, the address is in use.
async fn reuseport_on_both_sockets_shares_an_address(t: &mut Transcript) {
    let (first, plain) = (sharing(), TcpSocket::new_v4().unwrap());
    first.bind(loopback()).unwrap();
    plain.bind(loopback()).unwrap();
    let (shared, taken) = (first.local_addr().unwrap(), plain.local_addr().unwrap());
    let second = sharing();
    t.note("set on both", second.bind(shared));
    let both = [first.local_addr(), second.local_addr()];
    t.note("where the two are", both);
    let third = TcpSocket::new_v4().unwrap();
    t.note("set on the first alone", third.bind(shared));
    t.note("set on the second alone", sharing().bind(taken));
}

/// Sockets that `SO_REUSEPORT` put on one address all listen, and more bind
/// beside them. A connection goes to one listener, which the system picks.
async fn with_reuseport_both_sockets_listen(t: &mut Transcript) {
    let (first, second) = (sharing(), sharing());
    first.bind(loopback()).unwrap();
    let addr = first.local_addr().unwrap();
    t.note("the second binds", second.bind(addr));
    let (first, second) = (first.listen(8), second.listen(8));
    t.note("the first listens", first.as_ref().map(drop));
    t.note("the second listens", second.as_ref().map(drop));
    t.note("a third binds", sharing().bind(addr));
    let (first, second) = (first.unwrap(), second.unwrap());
    let _client = TcpStream::connect(addr).await.unwrap();
    let accepted = [soon(first.accept()).await, soon(second.accept()).await];
    // An accept that fails has accepted nothing.
    let accepted = accepted
        .iter()
        .filter(|accepted| matches!(accepted, Poll::Ready(Ok(_))));
    t.note("how many of them accept the connection", accepted.count());
}

/// `SO_REUSEPORT` lets a socket bind beside a listener and connect from
/// there: its peer sees the address of the listener.
async fn with_reuseport_a_socket_connects_from_the_port_of_a_listener(t: &mut Transcript) {
    let (_listener, addr) = listener_of(sharing());
    t.note("the listener", addr);
    let (other, to) = a_listener().await;
    let socket = sharing();
    t.note("a socket binds beside it", socket.bind(addr));
    let (stream, _server, peer) = ends(socket.connect(to), &other).await;
    t.note("the stream, of itself", stream.local_addr());
    t.note("another listener, of who it accepted", peer);
}

/// The flags of a new socket are off, and each reads back as it was set.
async fn the_flags_of_a_socket_are_off_until_set(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    t.note("reuseaddr", socket.reuseaddr());
    t.note("set_reuseaddr", socket.set_reuseaddr(true));
    t.note("reuseaddr, once set", socket.reuseaddr());
    t.note("reuseport", socket.reuseport());
    t.note("set_reuseport", socket.set_reuseport(true));
    t.note("reuseport, once set", socket.reuseport());
    t.note("nodelay", socket.nodelay());
    t.note("set_nodelay", socket.set_nodelay(true));
    t.note("nodelay, once set", socket.nodelay());
    t.note("keepalive", socket.keepalive());
    t.note("set_keepalive", socket.set_keepalive(true));
    t.note("keepalive, once set", socket.keepalive());
}

/// A new socket has no linger, and `set_zero_linger` gives it one of zero.
async fn a_socket_has_no_linger_until_it_is_given_one(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    t.note("linger", socket.linger().map(Dbg));
    t.note("set_zero_linger", socket.set_zero_linger());
    t.note("linger, once set", socket.linger().map(Dbg));
}

/// `TCP_NODELAY` passes from a socket to the stream it connects, and to those
/// it accepts: Linux copies a listener's options. The other end has its own.
async fn a_socket_passes_nodelay_to_its_streams(t: &mut Transcript) {
    let (listener, addr) = a_listener().await;
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_nodelay(true).unwrap();
    let (stream, server, _) = ends(socket.connect(addr), &listener).await;
    t.note("connected, nodelay", stream.nodelay());
    t.note("connected, nodelay of the peer", server.nodelay());
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_nodelay(true).unwrap();
    let (listener, addr) = listener_of(socket);
    let (client, server, _) = ends(TcpStream::connect(addr), &listener).await;
    t.note("accepted, nodelay", server.nodelay());
    t.note("accepted, nodelay of the peer", client.nodelay());
}

/// A linger of zero set on a socket is that of its streams. Dropped, such a
/// stream resets its connection: the peer reads an error, and not the end.
async fn a_socket_passes_a_linger_of_zero_to_its_streams(t: &mut Transcript) {
    let (listener, addr) = a_listener().await;
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_zero_linger().unwrap();
    let (stream, mut server, _) = ends(socket.connect(addr), &listener).await;
    t.note("connected, linger", stream.linger().map(Dbg));
    drop(stream);
    settle().await;
    let read = server.read(&mut [0; 8]).await;
    t.note("connected and dropped, the peer reads", read);
    let socket = TcpSocket::new_v4().unwrap();
    socket.set_zero_linger().unwrap();
    let (listener, addr) = listener_of(socket);
    let (mut client, server, _) = ends(TcpStream::connect(addr), &listener).await;
    t.note("accepted, linger", server.linger().map(Dbg));
    drop(server);
    settle().await;
    let read = client.read(&mut [0; 8]).await;
    t.note("accepted and dropped, the peer reads", read);
}

/// A linger time is kept in whole seconds, and `None` turns it off. Tokio
/// deprecates setting one, since closing the socket then blocks the thread.
#[allow(deprecated)]
async fn a_linger_time_is_kept_in_whole_seconds(t: &mut Transcript) {
    let socket = TcpSocket::new_v4().unwrap();
    let time = Duration::from_millis(1500);
    t.note("set_linger to 1.5s", socket.set_linger(Some(time)));
    t.note("linger", socket.linger().map(Dbg));
    t.note("set_linger to none", socket.set_linger(None));
    t.note("linger after", socket.linger().map(Dbg));
}

cases!(
    a_socket_has_no_address_until_it_binds,
    a_socket_binds_once,
    a_socket_keeps_to_its_family,
    binding_an_address_the_host_does_not_have,
    a_bound_socket_listens_where_it_bound,
    a_socket_that_never_bound_listens,
    connections_wait_in_the_backlog,
    a_backlog_of_one_holds_two_connections,
    a_socket_that_never_bound_connects,
    a_bound_socket_connects_from_where_it_bound,
    a_socket_bound_to_every_address_connects_from_one,
    bytes_cross_a_connection_made_by_sockets,
    nobody_listening_refuses_a_socket,
    no_route_leads_a_socket_beyond_the_host,
    an_ipv6_socket_binds_listens_and_connects,
    binding_an_address_in_use,
    reuseaddr_on_both_sockets_shares_an_address,
    with_reuseaddr_only_one_socket_listens,
    sockets_on_one_port_connect_to_different_peers,
    an_open_connection_keeps_the_address_of_its_listener,
    the_end_that_closes_first_keeps_its_address_for_a_while,
    reuseport_on_both_sockets_shares_an_address,
    with_reuseport_both_sockets_listen,
    with_reuseport_a_socket_connects_from_the_port_of_a_listener,
    the_flags_of_a_socket_are_off_until_set,
    a_socket_has_no_linger_until_it_is_given_one,
    a_socket_passes_nodelay_to_its_streams,
    a_socket_passes_a_linger_of_zero_to_its_streams,
    a_linger_time_is_kept_in_whole_seconds,
);
