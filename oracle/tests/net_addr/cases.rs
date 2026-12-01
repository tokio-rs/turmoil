use super::*;
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6};
use tokio_test::task;

const V4: Ipv4Addr = Ipv4Addr::LOCALHOST;
const V6: Ipv6Addr = Ipv6Addr::LOCALHOST;

/// An address beyond the host: none of its own, and no route leads there.
const BEYOND: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);

/// A listener on each loopback, both on one port, and that port.
async fn listeners() -> ((net::TcpListener, net::TcpListener), u16) {
    let on4 = net::TcpListener::bind((V4, 0)).await.unwrap();
    let port = on4.local_addr().unwrap().port();
    // Two ports that the system picks are the same one, once in a while,
    // and then a transcript has one symbol where it had two.
    let on6 = net::TcpListener::bind((V6, port)).await.unwrap();
    ((on4, on6), port)
}

/// A UDP socket on each loopback, both on one port, and that port.
async fn sockets() -> ((net::UdpSocket, net::UdpSocket), u16) {
    let on4 = net::UdpSocket::bind((V4, 0)).await.unwrap();
    let port = on4.local_addr().unwrap().port();
    let on6 = net::UdpSocket::bind((V6, port)).await.unwrap();
    ((on4, on6), port)
}

/// The loopbacks on `port`, as text: `127.0.0.1:port` and `[::1]:port`.
fn texts(port: u16) -> (String, String) {
    (format!("127.0.0.1:{port}"), format!("[::1]:{port}"))
}

/// Where a listener bound to `addr` is, short of its port: one that the
/// system picks may be one it picked before.
async fn listening<A: net::ToSocketAddrs>(addr: A) -> io::Result<IpAddr> {
    let listener = net::TcpListener::bind(addr).await?;
    Ok(listener.local_addr()?.ip())
}

/// The peer of a stream connected to `addr`.
async fn connected<A: net::ToSocketAddrs>(addr: A) -> io::Result<SocketAddr> {
    net::TcpStream::connect(addr).await?.peer_addr()
}

/// Where a UDP socket bound to `addr` is, short of its port.
async fn bound<A: net::ToSocketAddrs>(addr: A) -> io::Result<IpAddr> {
    let socket = net::UdpSocket::bind(addr).await?;
    Ok(socket.local_addr()?.ip())
}

/// A UDP socket on the loopback that `other` is on.
async fn beside(other: &net::UdpSocket) -> io::Result<net::UdpSocket> {
    net::UdpSocket::bind((other.local_addr()?.ip(), 0)).await
}

/// The peer of a UDP socket beside `other`, once it is connected to `addr`.
async fn aimed<A: net::ToSocketAddrs>(other: &net::UdpSocket, addr: A) -> io::Result<SocketAddr> {
    let socket = beside(other).await?;
    socket.connect(addr).await?;
    socket.peer_addr()
}

/// The datagram that has arrived at `socket`.
fn heard(socket: &net::UdpSocket) -> io::Result<Bytes<Vec<u8>>> {
    let mut buf = [0; 16];
    let n = socket.try_recv(&mut buf)?;
    Ok(Bytes(buf[..n].to_vec()))
}

/// What `to` gets of a datagram sent to `addr` from beside it.
async fn sent<A: net::ToSocketAddrs>(to: &net::UdpSocket, addr: A) -> io::Result<Bytes<Vec<u8>>> {
    let sender = beside(to).await?;
    sender.send_to(b"hello", addr).await?;
    settle().await;
    heard(to)
}

/// The addresses that `host` is looked up to.
async fn found<A: net::ToSocketAddrs>(host: A) -> io::Result<Vec<SocketAddr>> {
    Ok(net::lookup_host(host).await?.collect())
}

/// Whether `host` is looked up to loopbacks on `port`, and to nothing else.
/// Which of them, and how many, is up to the machine.
async fn loops<A: net::ToSocketAddrs>(host: A, port: u16) -> io::Result<bool> {
    let found = found(host).await?;
    let loopback = |addr: &SocketAddr| addr.ip().is_loopback() && addr.port() == port;
    Ok(!found.is_empty() && found.iter().all(loopback))
}

/// An address with its flow label and its scope. In an address, a transcript
/// leaves the flow label out, and a scope of zero.
type Whole = (SocketAddr, u32, u32);

fn whole(addr: SocketAddr) -> Whole {
    match addr {
        SocketAddr::V4(_) => (addr, 0, 0),
        SocketAddr::V6(v6) => (addr, v6.flowinfo(), v6.scope_id()),
    }
}

/// The addresses that `host` is looked up to, whole.
async fn found_whole<A: net::ToSocketAddrs>(host: A) -> io::Result<Vec<Whole>> {
    Ok(net::lookup_host(host).await?.map(whole).collect())
}

/// Addresses in slices: the one form that names several. The simulation
/// takes no slice yet, and what an arm takes is only known as it is compiled.
/// So `taken` is one of two methods. Where a slice is an address it is the
/// one below, and where that bound fails it is the one of `Untaken`, whose
/// addresses stand in for the slices that the rest of a case is written with.
struct Slices<A, const N: usize>([A; N]);

// Each arm calls one of the two.
#[allow(dead_code)]
impl<A: net::ToSocketAddrs + Copy, const N: usize> Slices<A, N> {
    /// The slices, where one is an address, which the transcript is told.
    fn taken(&self, t: &mut Transcript) -> Option<[A; N]> {
        t.note("a slice is taken for an address", true);
        Some(self.0)
    }
}

#[allow(dead_code)]
trait Untaken<const N: usize> {
    fn taken(&self, t: &mut Transcript) -> Option<[SocketAddr; N]>;
}

impl<A, const N: usize> Untaken<N> for Slices<A, N> {
    fn taken(&self, t: &mut Transcript) -> Option<[SocketAddr; N]> {
        t.note("a slice is taken for an address", false);
        None
    }
}

/// A listener binds to an address in every form that one has.
async fn a_listener_binds_to_every_form_of_address(t: &mut Transcript) {
    let v4 = SocketAddrV4::new(V4, 0);
    let v6 = SocketAddrV6::new(V6, 0, 0, 0);
    let host = String::from("127.0.0.1");
    t.note("SocketAddr", listening(SocketAddr::V4(v4)).await);
    t.note("SocketAddrV4", listening(v4).await);
    t.note("SocketAddrV6", listening(v6).await);
    t.note("(IpAddr, u16)", listening((IpAddr::V4(V4), 0)).await);
    t.note("(Ipv4Addr, u16)", listening((V4, 0)).await);
    t.note("(Ipv6Addr, u16)", listening((V6, 0)).await);
    t.note("&str", listening("127.0.0.1:0").await);
    t.note("&str, of IPv6", listening("[::1]:0").await);
    t.note("String", listening(String::from("127.0.0.1:0")).await);
    t.note("(&str, u16)", listening(("127.0.0.1", 0)).await);
    t.note("(&str, u16), of IPv6", listening(("::1", 0)).await);
    t.note("(String, u16)", listening((host, 0)).await);
}

/// A stream connects to an address in every form that one has.
async fn a_stream_connects_to_every_form_of_address(t: &mut Transcript) {
    let (_listeners, port) = listeners().await;
    let v4 = SocketAddrV4::new(V4, port);
    let v6 = SocketAddrV6::new(V6, port, 0, 0);
    let (dotted, bracketed) = texts(port);
    let host = String::from("127.0.0.1");
    t.note("SocketAddr", connected(SocketAddr::V4(v4)).await);
    t.note("SocketAddrV4", connected(v4).await);
    t.note("SocketAddrV6", connected(v6).await);
    t.note("(IpAddr, u16)", connected((IpAddr::V4(V4), port)).await);
    t.note("(Ipv4Addr, u16)", connected((V4, port)).await);
    t.note("(Ipv6Addr, u16)", connected((V6, port)).await);
    t.note("&str", connected(dotted.as_str()).await);
    t.note("&str, of IPv6", connected(bracketed.as_str()).await);
    t.note("String", connected(dotted).await);
    t.note("(&str, u16)", connected(("127.0.0.1", port)).await);
    t.note("(&str, u16), of IPv6", connected(("::1", port)).await);
    t.note("(String, u16)", connected((host, port)).await);
}

/// A UDP socket binds to an address in every form that one has.
async fn a_udp_socket_binds_to_every_form_of_address(t: &mut Transcript) {
    let v4 = SocketAddrV4::new(V4, 0);
    let v6 = SocketAddrV6::new(V6, 0, 0, 0);
    let host = String::from("127.0.0.1");
    t.note("SocketAddr", bound(SocketAddr::V4(v4)).await);
    t.note("SocketAddrV4", bound(v4).await);
    t.note("SocketAddrV6", bound(v6).await);
    t.note("(IpAddr, u16)", bound((IpAddr::V4(V4), 0)).await);
    t.note("(Ipv4Addr, u16)", bound((V4, 0)).await);
    t.note("(Ipv6Addr, u16)", bound((V6, 0)).await);
    t.note("&str", bound("127.0.0.1:0").await);
    t.note("&str, of IPv6", bound("[::1]:0").await);
    t.note("String", bound(String::from("127.0.0.1:0")).await);
    t.note("(&str, u16)", bound(("127.0.0.1", 0)).await);
    t.note("(&str, u16), of IPv6", bound(("::1", 0)).await);
    t.note("(String, u16)", bound((host, 0)).await);
}

/// A UDP socket takes its peer as an address in every form that one has.
async fn a_udp_socket_connects_to_every_form_of_address(t: &mut Transcript) {
    let ((on4, on6), port) = sockets().await;
    let v4 = SocketAddrV4::new(V4, port);
    let v6 = SocketAddrV6::new(V6, port, 0, 0);
    let (dotted, bracketed) = texts(port);
    let host = String::from("127.0.0.1");
    t.note("SocketAddr", aimed(&on4, SocketAddr::V4(v4)).await);
    t.note("SocketAddrV4", aimed(&on4, v4).await);
    t.note("SocketAddrV6", aimed(&on6, v6).await);
    t.note("(IpAddr, u16)", aimed(&on4, (IpAddr::V4(V4), port)).await);
    t.note("(Ipv4Addr, u16)", aimed(&on4, (V4, port)).await);
    t.note("(Ipv6Addr, u16)", aimed(&on6, (V6, port)).await);
    t.note("&str", aimed(&on4, dotted.as_str()).await);
    t.note("&str, of IPv6", aimed(&on6, bracketed.as_str()).await);
    t.note("String", aimed(&on4, dotted).await);
    t.note("(&str, u16)", aimed(&on4, ("127.0.0.1", port)).await);
    t.note("(&str, u16), of IPv6", aimed(&on6, ("::1", port)).await);
    t.note("(String, u16)", aimed(&on4, (host, port)).await);
}

/// A datagram is sent to an address in every form that one has.
async fn a_datagram_is_sent_to_every_form_of_address(t: &mut Transcript) {
    let ((on4, on6), port) = sockets().await;
    let v4 = SocketAddrV4::new(V4, port);
    let v6 = SocketAddrV6::new(V6, port, 0, 0);
    let (dotted, bracketed) = texts(port);
    let host = String::from("127.0.0.1");
    t.note("SocketAddr", sent(&on4, SocketAddr::V4(v4)).await);
    t.note("SocketAddrV4", sent(&on4, v4).await);
    t.note("SocketAddrV6", sent(&on6, v6).await);
    t.note("(IpAddr, u16)", sent(&on4, (IpAddr::V4(V4), port)).await);
    t.note("(Ipv4Addr, u16)", sent(&on4, (V4, port)).await);
    t.note("(Ipv6Addr, u16)", sent(&on6, (V6, port)).await);
    t.note("&str", sent(&on4, dotted.as_str()).await);
    t.note("&str, of IPv6", sent(&on6, bracketed.as_str()).await);
    t.note("String", sent(&on4, dotted).await);
    t.note("(&str, u16)", sent(&on4, ("127.0.0.1", port)).await);
    t.note("(&str, u16), of IPv6", sent(&on6, ("::1", port)).await);
    t.note("(String, u16)", sent(&on4, (host, port)).await);
}

/// What is an address already, in any form, is looked up to itself alone.
async fn lookup_host_gives_every_form_of_address_back(t: &mut Transcript) {
    let v4 = SocketAddrV4::new(V4, 80);
    let v6 = SocketAddrV6::new(V6, 80, 0, 0);
    let host = String::from("127.0.0.1");
    t.note("SocketAddr", found(SocketAddr::V4(v4)).await);
    t.note("SocketAddrV4", found(v4).await);
    t.note("SocketAddrV6", found(v6).await);
    t.note("(IpAddr, u16)", found((IpAddr::V4(V4), 80)).await);
    t.note("(Ipv4Addr, u16)", found((V4, 80)).await);
    t.note("(Ipv6Addr, u16)", found((V6, 80)).await);
    t.note("&str", found("127.0.0.1:80").await);
    t.note("&str, of IPv6", found("[::1]:80").await);
    t.note("String", found(String::from("127.0.0.1:80")).await);
    t.note("(&str, u16)", found(("127.0.0.1", 80)).await);
    t.note("(&str, u16), of IPv6", found(("::1", 80)).await);
    t.note("(String, u16)", found((host, 80)).await);
    t.note("the wildcard and no port", found("0.0.0.0:0").await);
}

/// A reference to an address, in any form, is as good as the address.
async fn a_reference_is_as_good_as_the_address(t: &mut Transcript) {
    let (_listeners, port) = listeners().await;
    let addr = SocketAddr::from((V4, port));
    let v6 = SocketAddrV6::new(V6, port, 0, 0);
    let (dotted, _) = texts(port);
    let pair = (String::from("127.0.0.1"), port);
    t.note("&SocketAddr", connected(&addr).await);
    t.note("&&SocketAddr", connected(&&addr).await);
    t.note("&SocketAddrV6", connected(&v6).await);
    t.note("&(Ipv4Addr, u16)", connected(&(V4, port)).await);
    t.note("&String", connected(&dotted).await);
    t.note("&&str", connected(&dotted.as_str()).await);
    t.note("&(&str, u16)", connected(&("127.0.0.1", port)).await);
    t.note("&(String, u16)", connected(&pair).await);
}

/// A connect tries the addresses of a slice in turn until one takes it, and
/// fails with the error of the last. A UDP socket finds its peer that way too.
async fn a_connect_tries_the_addresses_of_a_slice_in_turn(t: &mut Transcript) {
    let listener = net::TcpListener::bind((V4, 0)).await.unwrap();
    let addr = listener.local_addr().unwrap();
    // On the port of the listener, for one symbol to be both.
    let socket = net::UdpSocket::bind(addr).await.unwrap();
    // Nothing is on that port of the other loopback.
    let refusing = SocketAddr::from((V6, addr.port()));
    let beyond = SocketAddr::from((BEYOND, addr.port()));
    let addrs = [refusing, beyond, refusing, addr];
    let slices = Slices([&addrs[2..], &addrs[..2], &addrs[1..3], &addrs[..0]]);
    let Some([open, far, shut, none]) = slices.taken(t) else {
        return;
    };
    t.note("a stream, past one that refuses", connected(open).await);
    t.note("a stream, refused, then no route", connected(far).await);
    t.note("a stream, no route, then refused", connected(shut).await);
    t.note("a stream, with none", connected(none).await);
    t.note("a UDP socket, past one of IPv6", aimed(&socket, open).await);
    t.note("a UDP socket, with none", aimed(&socket, none).await);
}

/// A bind takes the first address of a slice that it can, and fails with the
/// error of the last.
async fn a_bind_takes_the_first_address_of_a_slice_that_it_can(t: &mut Transcript) {
    let held = net::TcpListener::bind((V4, 0)).await.unwrap();
    let in_use = held.local_addr().unwrap();
    let (on4, on6) = (SocketAddr::from((V4, 0)), SocketAddr::from((V6, 0)));
    let addrs = [SocketAddr::from((BEYOND, 0)), in_use, on6, on4];
    let slices = Slices([&addrs[..3], &addrs[2..], &addrs[..2], &addrs[..0]]);
    let Some([three, free, taken, none]) = slices.taken(t) else {
        return;
    };
    t.note("a listener, the third free", listening(three).await);
    t.note("a listener, ::1 and 127.0.0.1 free", listening(free).await);
    t.note("a listener, the last in use", listening(taken).await);
    t.note("a listener, with none", listening(none).await);
    // The address of a listener is free for a UDP socket.
    t.note("a UDP socket, the last free", bound(taken).await);
    t.note("a UDP socket, with none", bound(none).await);
}

/// A datagram goes to the first address of a slice, and to no other: not
/// when it cannot be sent to the first, either.
async fn a_datagram_goes_to_the_first_address_of_a_slice_alone(t: &mut Transcript) {
    let first = net::UdpSocket::bind((V4, 0)).await.unwrap();
    let second = net::UdpSocket::bind((V4, 0)).await.unwrap();
    let (to, other) = (first.local_addr().unwrap(), second.local_addr().unwrap());
    let addrs = [SocketAddr::from((V6, 80)), to, other];
    let slices = Slices([&addrs[1..], &addrs[..2], &addrs[..0]]);
    let Some([both, mixed, none]) = slices.taken(t) else {
        return;
    };
    t.note("the first of two gets", sent(&first, both).await);
    t.note("the second gets", heard(&second));
    t.note("to one of IPv6 first", sent(&first, mixed).await);
    t.note("to none", sent(&first, none).await);
}

/// `lookup_host` gives the addresses of a slice back: all of them, as they
/// are.
async fn lookup_host_gives_a_slice_back_whole(t: &mut Transcript) {
    let (v4, v6) = (SocketAddr::from((V4, 80)), SocketAddr::from((V6, 80)));
    let addrs = [v4, v6, v4];
    let slices = Slices([&addrs[..], &addrs[..0]]);
    let Some([all, none]) = slices.taken(t) else {
        return;
    };
    t.note("three, the last as the first", found(all).await);
    t.note("none", found(none).await);
}

/// An address is not looked up, so a call that is given one is done at its
/// first poll.
async fn an_address_is_taken_at_the_first_poll(t: &mut Transcript) {
    t.note("lookup_host", task::spawn(found("127.0.0.1:80")).poll());
    t.note("a listener", task::spawn(listening("127.0.0.1:0")).poll());
    t.note("a UDP socket", task::spawn(bound(("::1", 0))).poll());
}

/// An address of IPv6 needs no brackets before a port: text that is no
/// address is split at its last colon, and what is before it is one.
async fn an_ipv6_address_and_a_port_need_no_brackets(t: &mut Transcript) {
    let (_listeners, port) = listeners().await;
    let bare = format!("::1:{port}");
    t.note("lookup_host", found(bare.as_str()).await);
    t.note("a listener", listening("::1:0").await);
    t.note("a stream", connected(bare).await);
}

/// `localhost` is looked up to loopbacks, on the port asked for.
async fn lookup_host_finds_localhost_on_a_loopback(t: &mut Transcript) {
    let (text, host) = (String::from("localhost:80"), String::from("localhost"));
    t.note("&str", loops("localhost:80", 80).await);
    t.note("String", loops(text, 80).await);
    t.note("(&str, u16)", loops(("localhost", 80), 80).await);
    t.note("(String, u16)", loops((host, 80), 80).await);
}

/// A listener bound to `localhost` is on a loopback, where a stream
/// connected to `localhost` finds it.
async fn a_stream_finds_a_listener_at_localhost(t: &mut Transcript) {
    let listener = net::TcpListener::bind("localhost:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    t.note("the listener is on a loopback", addr.ip().is_loopback());
    let peer = connected(("localhost", addr.port())).await;
    t.note("a stream finds it there", peer.map(|peer| peer == addr));
}

/// A UDP socket bound to `localhost` is on a loopback, where a datagram
/// sent to `localhost` finds it, and where one connected to it has its peer.
async fn a_datagram_finds_a_udp_socket_at_localhost(t: &mut Transcript) {
    let socket = net::UdpSocket::bind("localhost:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    let name = ("localhost", addr.port());
    t.note("the socket is on a loopback", addr.ip().is_loopback());
    t.note("a datagram arrives there", sent(&socket, name).await);
    let peer = aimed(&socket, name).await;
    t.note("a peer is found there", peer.map(|peer| peer == addr));
}

/// A name is the same name in capitals.
async fn localhost_in_capitals_is_localhost(t: &mut Transcript) {
    t.note("LOCALHOST", loops("LOCALHOST:80", 80).await);
    t.note("LocalHost", loops(("LocalHost", 80), 80).await);
}

/// Text without a port is no address, whatever else it is, and nothing is
/// looked up.
async fn text_without_a_port_is_invalid_input(t: &mut Transcript) {
    t.note("an address", found("127.0.0.1").await);
    t.note("an address of IPv6, in brackets", found("[::1]").await);
    t.note("a name", found("localhost").await);
    t.note("nothing", found("").await);
}

/// What follows the last colon is read the way `u16` reads a number: zeros
/// and a plus sign before it count for nothing, and it has to fit.
async fn a_port_in_text_is_read_as_a_u16(t: &mut Transcript) {
    t.note("80", found("127.0.0.1:80").await);
    t.note("zeros before it", found("127.0.0.1:0080").await);
    t.note("a plus sign before it", found("127.0.0.1:+80").await);
    t.note("65535", found("127.0.0.1:65535").await);
    t.note("65536", found("127.0.0.1:65536").await);
    t.note("a minus sign before it", found("127.0.0.1:-80").await);
    t.note("the name of a service", found("127.0.0.1:http").await);
    t.note("nothing", found("127.0.0.1:").await);
    t.note("a newline after it", found("127.0.0.1:80\n").await);
}

/// Text that is no address fails every call that takes one, the same way.
async fn every_call_refuses_text_that_is_no_address(t: &mut Transcript) {
    let socket = net::UdpSocket::bind((V4, 0)).await.unwrap();
    t.note("lookup_host", found("nowhere").await);
    t.note("a listener", listening("nowhere").await);
    t.note("a stream", connected("nowhere").await);
    t.note("a UDP socket", bound("nowhere").await);
    t.note("the peer of a UDP socket", socket.connect("nowhere").await);
    t.note("a datagram", socket.send_to(b"hello", "nowhere").await);
}

/// A name that nobody has fails every call that takes one, the same way: by
/// an error of the resolver, which has no kind.
async fn a_name_that_nobody_has_fails_the_lookup(t: &mut Transcript) {
    let socket = net::UdpSocket::bind((V4, 0)).await.unwrap();
    let (text, pair) = ("nobody.invalid:80", ("nobody.invalid", 80));
    t.note("lookup_host", found(text).await);
    t.note("a listener", listening(text).await);
    t.note("a stream", connected(pair).await);
    t.note("a UDP socket", bound(pair).await);
    t.note("the peer of a UDP socket", socket.connect(text).await);
    t.note("a datagram", socket.send_to(b"hello", pair).await);
}

/// Text that ends in a port and is no address is looked up as a name, which
/// nobody has. A bare address of IPv6 is such text: its last part is the port.
async fn text_that_is_nearly_an_address_is_looked_up_as_a_name(t: &mut Transcript) {
    t.note("a part past 255", found("256.0.0.1:80").await);
    t.note("nothing before the port", found(":80").await);
    t.note("a space before it", found(" 127.0.0.1:80").await);
    t.note("a URL", found("http://127.0.0.1:80").await);
    t.note("brackets in a (&str, u16)", found(("[::1]", 80)).await);
    t.note("an address of IPv6, bare", found("::1").await);
}

/// The C library's resolver reads the old ways to write an address of IPv4,
/// which `std` does not: in fewer parts, and in other bases.
async fn the_resolver_reads_the_old_forms_of_ipv4(t: &mut Transcript) {
    t.note("two parts", found("127.1:80").await);
    t.note("one number", found("2130706433:80").await);
    t.note("hexadecimal", found(("0x7f.0.0.1", 80)).await);
    t.note("octal", found(("0177.0.0.1", 80)).await);
}

/// The C library's resolver reads a scope after an address of IPv6, which
/// `std` does not in a host: as a number, or as the name of an interface.
async fn the_resolver_reads_a_scope_in_a_host_of_ipv6(t: &mut Transcript) {
    t.note("a number", found_whole(("::1%1", 80)).await);
    t.note("an interface", found_whole(("fe80::1%lo", 80)).await);
}

/// A name with a NUL in it is never asked after.
async fn a_name_with_a_nul_in_it_is_invalid_input(t: &mut Transcript) {
    t.note("&str", found("local\0host:80").await);
    t.note("(&str, u16)", found(("local\0host", 80)).await);
}

/// `lookup_host` gives an address back with its flow label and its scope.
/// Text says a scope after a `%`, in the brackets.
async fn lookup_host_keeps_the_flow_and_the_scope_of_an_address(t: &mut Transcript) {
    t.note(
        "SocketAddrV6",
        found_whole(SocketAddrV6::new(V6, 80, 7, 9)).await,
    );
    t.note("&str", found_whole("[::1%9]:80").await);
}

/// The flow label and the scope of an address of IPv6 mean nothing on a
/// loopback: a socket bound to such an address is there, and has neither.
async fn a_socket_binds_to_a_v6_address_with_a_flow_and_a_scope(t: &mut Transcript) {
    let anywhere = SocketAddrV6::new(V6, 0, 7, 9);
    let listener = net::TcpListener::bind(anywhere).await.unwrap();
    let addr = listener.local_addr().unwrap();
    t.note("a listener", whole(addr));
    // On the port of the listener, for one symbol to be both.
    let there = SocketAddrV6::new(V6, addr.port(), 7, 9);
    let socket = net::UdpSocket::bind(there).await.unwrap();
    t.note("a UDP socket", whole(socket.local_addr().unwrap()));
}

/// A flow label or a scope on the address of a loopback does not keep a
/// stream from connecting there, to a peer that has neither.
async fn a_stream_connects_to_a_v6_address_with_a_flow_and_a_scope(t: &mut Transcript) {
    let listener = net::TcpListener::bind((V6, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let flow = SocketAddrV6::new(V6, port, 7, 0);
    let scope = SocketAddrV6::new(V6, port, 0, 9);
    let text = format!("[::1%9]:{port}");
    t.note("a flow label", connected(flow).await.map(whole));
    t.note("a scope", connected(scope).await.map(whole));
    t.note("a scope, in text", connected(text).await.map(whole));
}

/// A flow label or a scope on the address of a loopback does not keep a
/// datagram from arriving there.
async fn a_datagram_is_sent_to_a_v6_address_with_a_flow_and_a_scope(t: &mut Transcript) {
    let on6 = net::UdpSocket::bind((V6, 0)).await.unwrap();
    let port = on6.local_addr().unwrap().port();
    let flow = SocketAddrV6::new(V6, port, 7, 0);
    let scope = SocketAddrV6::new(V6, port, 0, 9);
    let text = format!("[::1%9]:{port}");
    t.note("a flow label", sent(&on6, flow).await);
    t.note("a scope", sent(&on6, scope).await);
    t.note("a scope, in text", sent(&on6, text).await);
}

/// A UDP socket connected to the address of a loopback with a flow label
/// and a scope has a peer with neither, and hears from it.
async fn a_udp_socket_hears_a_peer_named_with_a_flow_and_a_scope(t: &mut Transcript) {
    let peer = net::UdpSocket::bind((V6, 0)).await.unwrap();
    let port = peer.local_addr().unwrap().port();
    let socket = beside(&peer).await.unwrap();
    let to = socket.local_addr().unwrap();
    let named = SocketAddrV6::new(V6, port, 7, 9);
    t.note("connect", socket.connect(named).await);
    t.note("the peer", socket.peer_addr().map(whole));
    t.note("the peer sends", peer.send_to(b"hello", to).await);
    settle().await;
    t.note("the socket receives", heard(&socket));
}

cases!(
    a_listener_binds_to_every_form_of_address,
    a_stream_connects_to_every_form_of_address,
    a_udp_socket_binds_to_every_form_of_address,
    a_udp_socket_connects_to_every_form_of_address,
    a_datagram_is_sent_to_every_form_of_address,
    lookup_host_gives_every_form_of_address_back,
    a_reference_is_as_good_as_the_address,
    a_connect_tries_the_addresses_of_a_slice_in_turn,
    a_bind_takes_the_first_address_of_a_slice_that_it_can,
    a_datagram_goes_to_the_first_address_of_a_slice_alone,
    lookup_host_gives_a_slice_back_whole,
    an_address_is_taken_at_the_first_poll,
    an_ipv6_address_and_a_port_need_no_brackets,
    lookup_host_finds_localhost_on_a_loopback,
    a_stream_finds_a_listener_at_localhost,
    a_datagram_finds_a_udp_socket_at_localhost,
    localhost_in_capitals_is_localhost,
    text_without_a_port_is_invalid_input,
    a_port_in_text_is_read_as_a_u16,
    every_call_refuses_text_that_is_no_address,
    a_name_that_nobody_has_fails_the_lookup,
    text_that_is_nearly_an_address_is_looked_up_as_a_name,
    the_resolver_reads_the_old_forms_of_ipv4,
    the_resolver_reads_a_scope_in_a_host_of_ipv6,
    a_name_with_a_nul_in_it_is_invalid_input,
    lookup_host_keeps_the_flow_and_the_scope_of_an_address,
    a_socket_binds_to_a_v6_address_with_a_flow_and_a_scope,
    a_stream_connects_to_a_v6_address_with_a_flow_and_a_scope,
    a_datagram_is_sent_to_a_v6_address_with_a_flow_and_a_scope,
    a_udp_socket_hears_a_peer_named_with_a_flow_and_a_scope,
);
