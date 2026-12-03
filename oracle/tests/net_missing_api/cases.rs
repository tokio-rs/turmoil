use super::*;
use std::cell::Cell;
use std::io::{self, ErrorKind, IoSlice, Read, Write};
use std::net::SocketAddr;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt, Interest, ReadBuf};
use tokio_test::task;

/// The bytes that a read left at the start of `buf`.
fn bytes(read: io::Result<usize>, buf: &[u8]) -> io::Result<Bytes<&[u8]>> {
    read.map(|n| Bytes(&buf[..n]))
}

/// The datagram that a receive left at the start of `buf`, and who sent
/// it.
fn datagram(
    received: io::Result<(usize, SocketAddr)>,
    buf: &[u8],
) -> io::Result<(Bytes<&[u8]>, SocketAddr)> {
    received.map(|(n, from)| (Bytes(&buf[..n]), from))
}

/// Who an accept accepted.
fn accepted<S>(accept: io::Result<(S, SocketAddr)>) -> io::Result<SocketAddr> {
    accept.map(|(_, peer)| peer)
}

/// A socket, another that sends to it, and the address of the first.
/// Neither is connected: Tokio documents `recv` and `poll_recv` to fail
/// then. On Linux they do not, and receive from anyone.
async fn udp_pair() -> (net::UdpSocket, net::UdpSocket, SocketAddr) {
    let socket = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sender = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = socket.local_addr().unwrap();
    (socket, sender, addr)
}

/// A socket connected to a closed port: one that a socket had, and gave
/// up. What is sent there is refused. No case binds port 0 after that, so
/// the port is handed to no other socket.
async fn connected_to_a_closed_port() -> net::UdpSocket {
    let (gone, socket, closed) = udp_pair().await;
    drop(gone);
    socket.connect(closed).await.unwrap();
    socket
}

/// `try_read_buf` appends what has arrived to a buffer, and waits for
/// nothing: not for bytes, and not at the end of the stream.
async fn try_read_buf_appends_what_has_arrived(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let mut buf = Vec::with_capacity(16);
    settle().await;
    t.note("before anything is sent", server.try_read_buf(&mut buf));
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("once it has arrived", server.try_read_buf(&mut buf));
    client.write_all(b" world").await.unwrap();
    settle().await;
    t.note("once more has arrived", server.try_read_buf(&mut buf));
    t.note("the buffer", Bytes(&buf));
    client.shutdown().await.unwrap();
    settle().await;
    t.note("at the end of the stream", server.try_read_buf(&mut buf));
}

/// `try_read_buf` reads no more than the buffer has room for, and what is
/// left stays in the stream. With no room it reads nothing, and says so as
/// the end of a stream does.
async fn try_read_buf_reads_no_more_than_the_room_left(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let mut store = [0; 8];
    let mut room = store.as_mut_slice();
    client.write_all(b"hello world").await.unwrap();
    settle().await;
    t.note("into room for eight", server.try_read_buf(&mut room));
    t.note("into no room", server.try_read_buf(&mut room));
    t.note("what was read", Bytes(store));
    let mut rest = Vec::with_capacity(16);
    t.note("into room for the rest", server.try_read_buf(&mut rest));
    t.note("the rest", Bytes(rest));
}

/// `try_write_vectored` writes its slices in order, as one run of bytes,
/// and tells how many it took. After a shutdown it takes none.
async fn try_write_vectored_writes_its_slices_as_one_run(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let slices = [b"hello".as_slice(), b"", b" world"].map(IoSlice::new);
    settle().await;
    t.note("write", client.try_write_vectored(&slices));
    let mut buf = [0; 11];
    let read = server.read_exact(&mut buf).await;
    t.note("the peer reads", read.map(|_| Bytes(buf)));
    t.note("write no slices", client.try_write_vectored(&[]));
    client.shutdown().await.unwrap();
    t.note("write after a shutdown", client.try_write_vectored(&slices));
}

/// `try_read_buf` is on the read half of a stream and `try_write_vectored`
/// on its write half, borrowed or owned, and they do as on the stream.
async fn the_halves_of_a_stream_read_into_a_buffer_and_write_slices(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let slices = [b"he".as_slice(), b"llo"].map(IoSlice::new);
    let mut buf = Vec::with_capacity(16);
    server.write_all(b"hello").await.unwrap();
    settle().await;
    let (read, write) = client.split();
    t.note("a borrowed half reads", read.try_read_buf(&mut buf));
    t.note("a borrowed half writes", write.try_write_vectored(&slices));
    server.write_all(b" world").await.unwrap();
    settle().await;
    let (read, write) = client.into_split();
    t.note("an owned half reads", read.try_read_buf(&mut buf));
    t.note("an owned half writes", write.try_write_vectored(&slices));
    t.note("what the halves read", Bytes(&buf));
    let mut written = [0; 10];
    let read = server.read_exact(&mut written).await;
    t.note("what the halves wrote", read.map(|_| Bytes(written)));
}

/// `try_io` runs its closure only while the stream is ready. A closure
/// that would block ends that, until more arrives.
async fn try_io_runs_the_closure_only_when_ready(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let ran = Cell::new(false);
    let try_io = |answer: io::Result<&'static str>| {
        ran.set(false);
        let closure = || {
            ran.set(true);
            answer
        };
        client.try_io(Interest::READABLE, closure)
    };
    settle().await;
    t.note("with nothing to read", try_io(Ok("ran")));
    t.note("the closure ran", ran.get());
    server.write_all(b"x").await.unwrap();
    settle().await;
    t.note("once a byte has arrived", try_io(Ok("ran")));
    // With the byte read, a closure that reads would block.
    let mut buf = [0; 1];
    t.note("read the byte", bytes(client.try_read(&mut buf), &buf));
    let blocked = try_io(Err(ErrorKind::WouldBlock.into()));
    t.note("a closure that would block", blocked);
    t.note("the closure ran", ran.get());
    t.note("after that", try_io(Ok("ran")));
    t.note("the closure ran", ran.get());
    server.write_all(b"y").await.unwrap();
    settle().await;
    t.note("once another byte has arrived", try_io(Ok("ran")));
}

/// `try_io` hands back what its closure returns. An error that is no
/// `WouldBlock` leaves the socket as ready as it was.
async fn udp_try_io_hands_back_what_the_closure_returns(t: &mut Transcript) {
    let socket = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let sending = || socket.try_io(Interest::WRITABLE, || Ok("sent"));
    let failing = || Err::<&str, _>(ErrorKind::InvalidData.into());
    settle().await;
    t.note("a value", sending());
    t.note("an error", socket.try_io(Interest::WRITABLE, failing));
    t.note("a value again", sending());
    let received = socket.try_io(Interest::READABLE, || Ok("received"));
    t.note("with nothing to receive", received);
}

/// `async_io` waits until the stream is ready, and runs its closure then.
async fn async_io_waits_until_the_stream_is_ready(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let ran = Cell::new(false);
    let closure = || {
        ran.set(true);
        Ok("ran")
    };
    let mut waiting = task::spawn(client.async_io(Interest::READABLE, closure));
    t.note("with nothing to read", waiting.poll());
    t.note("the closure ran", ran.get());
    server.write_all(b"x").await.unwrap();
    settle().await;
    t.note("woken once a byte has arrived", waiting.is_woken());
    t.note("then", waiting.poll());
}

/// When its closure would block, `async_io` waits for the socket to be
/// ready again, and runs the closure again.
async fn udp_async_io_waits_again_when_the_closure_would_block(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    sender.send_to(b"one", addr).await.unwrap();
    settle().await;
    // With the datagram received, a closure that receives would block.
    let mut buf = [0; 8];
    let received = socket.try_recv(&mut buf);
    t.note("receive the datagram", bytes(received, &buf));
    let calls = Cell::new(0);
    let closure = || match calls.replace(calls.get() + 1) {
        0 => Err(ErrorKind::WouldBlock.into()),
        _ => Ok("ran"),
    };
    let mut waiting = task::spawn(socket.async_io(Interest::READABLE, closure));
    t.note("a closure that would block", waiting.poll());
    t.note("calls of the closure", calls.get());
    sender.send_to(b"two", addr).await.unwrap();
    settle().await;
    t.note("woken once another has arrived", waiting.is_woken());
    t.note("then", waiting.poll());
    t.note("calls of the closure", calls.get());
}

/// A stream starts without a linger, and tells the one it was given. That
/// is kept in whole seconds, so less than a second is a linger of zero.
#[allow(deprecated)]
async fn linger_is_told_as_it_was_set(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    t.note("at first", client.linger().map(Dbg));
    let set = client.set_linger(Some(Duration::from_secs(2)));
    t.note("set to two seconds", set);
    t.note("then", client.linger().map(Dbg));
    let set = client.set_linger(Some(Duration::from_millis(500)));
    t.note("set to half a second", set);
    t.note("then", client.linger().map(Dbg));
    t.note("set to none", client.set_linger(None));
    t.note("then", client.linger().map(Dbg));
    t.note("set to zero", client.set_zero_linger());
    t.note("then", client.linger().map(Dbg));
}

/// A stream with a linger of zero is reset when it is dropped: its peer
/// reads what was sent, and then an error where the end would be.
async fn a_zero_linger_resets_the_connection_on_drop(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"last").await.unwrap();
    t.note("set to zero", client.set_zero_linger());
    settle().await;
    drop(client);
    settle().await;
    let mut buf = [0; 4];
    let read = server.read_exact(&mut buf).await;
    t.note("the peer reads", read.map(|_| Bytes(buf)));
    t.note("and then", server.read(&mut buf).await);
    t.note("and after that", server.read(&mut buf).await);
}

/// `take_error` takes the error of a reset off the stream: a second one
/// finds none, and the stream reads as ended and writes as broken.
async fn take_error_takes_a_reset_off_the_stream(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    t.note("at first", client.take_error());
    // A peer that closes with bytes unread resets the connection.
    client.write_all(b"unread").await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    t.note("once the peer has reset", client.take_error());
    t.note("again", client.take_error());
    t.note("read", client.read(&mut [0; 8]).await);
    t.note("write", client.write_all(b"more").await);
}

/// A datagram that a port refused leaves its error on the connected
/// socket. `take_error` takes it off: the next send goes out.
async fn udp_take_error_takes_a_refusal_off_the_socket(t: &mut Transcript) {
    let socket = connected_to_a_closed_port().await;
    t.note("at first", socket.take_error());
    t.note("send", socket.send(b"hello").await);
    settle().await;
    t.note("once it was refused", socket.take_error());
    t.note("again", socket.take_error());
    t.note("send again", socket.send(b"hello").await);
}

/// A receive that waits is told of a refusal in place of a datagram, once.
/// So is a peek: it leaves a datagram where it is, and not a refusal.
async fn a_refusal_is_told_once_to_a_receive_or_a_peek_that_waits(t: &mut Transcript) {
    let socket = connected_to_a_closed_port().await;
    let mut buf = Vec::with_capacity(16);
    t.note("send", socket.send(b"hello").await);
    t.note("recv_buf", soon(socket.recv_buf(&mut buf)).await);
    t.note("recv_buf again", soon(socket.recv_buf(&mut buf)).await);
    t.note("send again", socket.send(b"hello").await);
    t.note("peek_sender", soon(socket.peek_sender()).await);
    let received = soon(socket.recv_buf(&mut buf)).await;
    t.note("recv_buf after the peek", received);
}

/// `poll_recv` and the receives that do not wait look for datagrams alone:
/// a refusal wakes no task, and none of them is told. It stays for the next
/// `poll_send`, which reports it once, in place of sending.
async fn poll_recv_and_the_receives_that_do_not_wait_miss_a_refusal(t: &mut Transcript) {
    let socket = connected_to_a_closed_port().await;
    let mut store = [0; 8];
    let mut buf = ReadBuf::new(&mut store);
    let mut mock = task::spawn(());
    settle().await;
    let polled = mock.enter(|cx, _| socket.poll_recv(cx, &mut buf));
    t.note("poll_recv", polled);
    let polled = mock.enter(|cx, _| socket.poll_send(cx, b"hello"));
    t.note("poll_send", polled);
    settle().await;
    t.note("woken once it was refused", mock.is_woken());
    let polled = mock.enter(|cx, _| socket.poll_recv(cx, &mut buf));
    t.note("poll_recv again", polled);
    t.note("try_recv_buf", socket.try_recv_buf(&mut Vec::new()));
    t.note("try_peek_sender", socket.try_peek_sender());
    let polled = mock.enter(|cx, _| socket.poll_send(cx, b"hello"));
    t.note("the next poll_send", polled);
    let polled = mock.enter(|cx, _| socket.poll_send(cx, b"hello"));
    t.note("the poll_send after", polled);
}

/// A stream turned into one of `std` is the same connection, and does not
/// wait. Turned back, it reads what arrived meanwhile.
async fn a_stream_goes_to_std_and_back(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    t.note("its addresses", (client.local_addr(), client.peer_addr()));
    let mut as_std = client.into_std().unwrap();
    t.note("as std", (as_std.local_addr(), as_std.peer_addr()));
    let mut buf = [0; 8];
    t.note("a read with nothing sent", as_std.read(&mut buf));
    server.write_all(b"hello").await.unwrap();
    settle().await;
    let read = as_std.read(&mut buf);
    t.note("a read once it has arrived", bytes(read, &buf));
    t.note("a write", as_std.write_all(b"world"));
    server.write_all(b"again").await.unwrap();
    let mut client = net::TcpStream::from_std(as_std).unwrap();
    t.note("back from std", (client.local_addr(), client.peer_addr()));
    let read = client.read_exact(&mut buf[..5]).await;
    t.note("a read", read.map(|_| Bytes(&buf[..5])));
    let read = server.read_exact(&mut buf[..5]).await;
    t.note("the peer reads", read.map(|_| Bytes(&buf[..5])));
}

/// A listener turned into one of `std` keeps listening, and does not wait.
/// Turned back, it accepts who connected meanwhile.
async fn a_listener_goes_to_std_and_back(t: &mut Transcript) {
    let listener = net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    t.note("the listener", addr);
    let as_std = listener.into_std().unwrap();
    t.note("as std", as_std.local_addr());
    t.note("an accept with nobody there", accepted(as_std.accept()));
    let client = net::TcpStream::connect(addr).await.unwrap();
    t.note("who connects meanwhile", client.local_addr());
    let listener = net::TcpListener::from_std(as_std).unwrap();
    t.note("back from std", listener.local_addr());
    t.note("an accept", accepted(listener.accept().await));
}

/// A socket turned into one of `std` is the same socket, and does not
/// wait. Turned back, it receives what arrived meanwhile.
async fn a_udp_socket_goes_to_std_and_back(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    t.note("the socket", addr);
    let as_std = socket.into_std().unwrap();
    t.note("as std", as_std.local_addr());
    let mut buf = [0; 8];
    t.note("a receive with nothing sent", as_std.recv(&mut buf));
    sender.send_to(b"one", addr).await.unwrap();
    settle().await;
    let received = as_std.recv(&mut buf);
    t.note("a receive once it has arrived", bytes(received, &buf));
    sender.send_to(b"two", addr).await.unwrap();
    let socket = net::UdpSocket::from_std(as_std).unwrap();
    t.note("back from std", socket.local_addr());
    t.note("a receive", bytes(socket.recv(&mut buf).await, &buf));
}

/// `peek` reads the datagram at the head of the queue and leaves it there,
/// however little of it there was room for.
async fn udp_peek_leaves_the_datagram(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    sender.send_to(b"hello", addr).await.unwrap();
    let (mut whole, mut two, mut received) = ([0; 8], [0; 2], [0; 8]);
    t.note("peek", bytes(socket.peek(&mut whole).await, &whole));
    let peeked = socket.peek(&mut two).await;
    t.note("peek with room for two", bytes(peeked, &two));
    let read = socket.recv(&mut received).await;
    t.note("receive", bytes(read, &received));
    let peeked = soon(socket.peek(&mut whole)).await;
    t.note("peek with nothing left", peeked);
}

/// `peek_sender` waits for a datagram, and tells who sent the first in the
/// queue, which stays there. An empty datagram has a sender too.
async fn peek_sender_tells_who_sent_the_first_datagram(t: &mut Transcript) {
    let (socket, first, addr) = udp_pair().await;
    let second = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    t.note("the first sender", first.local_addr());
    t.note("the second sender", second.local_addr());
    t.note("with nothing sent", soon(socket.peek_sender()).await);
    first.send_to(b"", addr).await.unwrap();
    settle().await;
    second.send_to(b"two", addr).await.unwrap();
    t.note("who sent the first", socket.peek_sender().await);
    t.note("again", socket.peek_sender().await);
    let mut buf = [0; 8];
    let received = socket.recv_from(&mut buf).await;
    t.note("receive", datagram(received, &buf));
    t.note("who sent the next", socket.peek_sender().await);
}

/// `try_peek`, `try_peek_from` and `try_peek_sender` find the datagram
/// that has arrived and leave it there. They wait for none.
async fn the_peeks_that_do_not_wait(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let (mut peeked, mut from, mut received) = ([0; 8], [0; 8], [0; 8]);
    t.note("the sender", sender.local_addr());
    settle().await;
    t.note("try_peek", bytes(socket.try_peek(&mut peeked), &peeked));
    let peek = socket.try_peek_from(&mut from);
    t.note("try_peek_from", datagram(peek, &from));
    t.note("try_peek_sender", socket.try_peek_sender());
    t.note("send a datagram", sender.send_to(b"hello", addr).await);
    settle().await;
    t.note("try_peek", bytes(socket.try_peek(&mut peeked), &peeked));
    let peek = socket.try_peek_from(&mut from);
    t.note("try_peek_from", datagram(peek, &from));
    t.note("try_peek_sender", socket.try_peek_sender());
    let receive = socket.try_recv_from(&mut received);
    t.note("receive", datagram(receive, &received));
}

/// `poll_peek` is pending until a datagram arrives, which wakes the task
/// that polled. It, `poll_peek_from` and `poll_peek_sender` then show the
/// datagram, and leave it there.
async fn the_peeks_that_are_polled(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let (mut store, mut received) = ([0; 8], [0; 8]);
    let mut buf = ReadBuf::new(&mut store);
    let mut mock = task::spawn(());
    t.note("the sender", sender.local_addr());
    let polled = mock.enter(|cx, _| socket.poll_peek(cx, &mut buf));
    t.note("poll_peek with nothing sent", polled);
    sender.send_to(b"hello", addr).await.unwrap();
    settle().await;
    t.note("woken once one has arrived", mock.is_woken());
    let polled = mock.enter(|cx, _| socket.poll_peek(cx, &mut buf));
    t.note("poll_peek", polled.map_ok(|()| Bytes(buf.filled())));
    buf.clear();
    let polled = mock.enter(|cx, _| socket.poll_peek_from(cx, &mut buf));
    let peeked = polled.map_ok(|from| (Bytes(buf.filled()), from));
    t.note("poll_peek_from", peeked);
    let polled = mock.enter(|cx, _| socket.poll_peek_sender(cx));
    t.note("poll_peek_sender", polled);
    let receive = socket.try_recv_from(&mut received);
    t.note("receive", datagram(receive, &received));
}

/// `recv_buf` appends a datagram to a buffer, after what the buffer holds,
/// and `recv_buf_from` tells who sent it as well.
async fn recv_buf_appends_each_datagram(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let mut buf = Vec::with_capacity(16);
    t.note("the sender", sender.local_addr());
    sender.send_to(b"hello", addr).await.unwrap();
    t.note("a datagram", socket.recv_buf(&mut buf).await);
    sender.send_to(b" world", addr).await.unwrap();
    let received = socket.recv_buf_from(&mut buf).await;
    t.note("another, and its sender", received);
    t.note("the buffer", Bytes(&buf));
    t.note("with nothing left", soon(socket.recv_buf(&mut buf)).await);
}

/// `recv_buf` reads no more of a datagram than the buffer has room for.
/// The rest of it is lost, and with no room so is all of it.
async fn recv_buf_cuts_a_datagram_to_the_room_left(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let mut store = [0; 8];
    let mut room = store.as_mut_slice();
    sender.send_to(b"hello world", addr).await.unwrap();
    t.note("into room for eight", socket.recv_buf(&mut room).await);
    sender.send_to(b"next", addr).await.unwrap();
    t.note("into no room", socket.recv_buf(&mut room).await);
    t.note("what was read", Bytes(store));
    let mut rest = Vec::with_capacity(16);
    t.note("after that", soon(socket.recv_buf(&mut rest)).await);
}

/// `try_recv_buf` appends a datagram that has arrived to a buffer, and
/// `try_recv_buf_from` tells who sent it as well. They wait for none.
async fn try_recv_buf_does_not_wait(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let mut buf = Vec::with_capacity(16);
    t.note("the sender", sender.local_addr());
    settle().await;
    t.note("with nothing sent", socket.try_recv_buf(&mut buf));
    t.note("nor with its sender", socket.try_recv_buf_from(&mut buf));
    sender.send_to(b"hello", addr).await.unwrap();
    settle().await;
    t.note("a datagram", socket.try_recv_buf(&mut buf));
    sender.send_to(b" world", addr).await.unwrap();
    settle().await;
    let received = socket.try_recv_buf_from(&mut buf);
    t.note("another, and its sender", received);
    t.note("the buffer", Bytes(&buf));
    t.note("with nothing left", socket.try_recv_buf(&mut buf));
}

/// `poll_recv` is pending until a datagram arrives, which wakes the task
/// that polled. Polled again, it fills the buffer.
async fn poll_recv_waits_for_a_datagram(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let mut store = [0; 8];
    let mut buf = ReadBuf::new(&mut store);
    let mut mock = task::spawn(());
    let polled = mock.enter(|cx, _| socket.poll_recv(cx, &mut buf));
    t.note("with nothing sent", polled);
    sender.send_to(b"hello", addr).await.unwrap();
    settle().await;
    t.note("woken once one has arrived", mock.is_woken());
    let polled = mock.enter(|cx, _| socket.poll_recv(cx, &mut buf));
    t.note("then", polled);
    t.note("the buffer", Bytes(buf.filled()));
}

/// `poll_recv_from` does as `poll_recv`, and tells who sent the datagram.
async fn poll_recv_from_tells_the_sender(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let mut store = [0; 8];
    let mut buf = ReadBuf::new(&mut store);
    let mut mock = task::spawn(());
    t.note("the sender", sender.local_addr());
    let polled = mock.enter(|cx, _| socket.poll_recv_from(cx, &mut buf));
    t.note("with nothing sent", polled);
    sender.send_to(b"hello", addr).await.unwrap();
    settle().await;
    t.note("woken once one has arrived", mock.is_woken());
    let polled = mock.enter(|cx, _| socket.poll_recv_from(cx, &mut buf));
    t.note("then", polled);
    t.note("the buffer", Bytes(buf.filled()));
}

/// `poll_recv` puts a datagram after what the buffer holds, and cuts it to
/// the room that is left.
async fn poll_recv_adds_to_what_the_buffer_holds(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let mut store = [0; 12];
    let mut buf = ReadBuf::new(&mut store);
    buf.put_slice(b"held:");
    let mut mock = task::spawn(());
    sender.send_to(b"hello", addr).await.unwrap();
    settle().await;
    let polled = mock.enter(|cx, _| socket.poll_recv(cx, &mut buf));
    t.note("a datagram", polled);
    t.note("the buffer", Bytes(buf.filled()));
    sender.send_to(b"world", addr).await.unwrap();
    settle().await;
    let polled = mock.enter(|cx, _| socket.poll_recv(cx, &mut buf));
    t.note("one longer than the room left", polled);
    t.note("the buffer", Bytes(buf.filled()));
}

/// `poll_recv` and `poll_recv_from` keep one waker between them, that of
/// the task which polled last: a datagram wakes that task, and no other.
async fn only_the_last_to_poll_a_receive_is_woken(t: &mut Transcript) {
    let (socket, sender, addr) = udp_pair().await;
    let mut store = [0; 8];
    let mut buf = ReadBuf::new(&mut store);
    let (mut first, mut last) = (task::spawn(()), task::spawn(()));
    let polled = first.enter(|cx, _| socket.poll_recv(cx, &mut buf));
    t.note("poll_recv in one task", polled);
    let polled = last.enter(|cx, _| socket.poll_recv_from(cx, &mut buf));
    t.note("poll_recv_from in another", polled);
    sender.send_to(b"hello", addr).await.unwrap();
    settle().await;
    t.note("the first is woken", first.is_woken());
    t.note("the last is woken", last.is_woken());
}

/// `poll_send` sends to the peer that the socket is connected to, and
/// fails on a socket that has none.
async fn poll_send_goes_to_the_connected_peer(t: &mut Transcript) {
    let (peer, socket, addr) = udp_pair().await;
    let mut mock = task::spawn(());
    t.note("the socket", socket.local_addr());
    settle().await;
    let polled = mock.enter(|cx, _| socket.poll_send(cx, b"hello"));
    t.note("with no peer", polled);
    socket.connect(addr).await.unwrap();
    let polled = mock.enter(|cx, _| socket.poll_send(cx, b"hello"));
    t.note("once connected", polled);
    let mut buf = [0; 8];
    let received = peer.recv_from(&mut buf).await;
    t.note("the peer receives", datagram(received, &buf));
}

/// `poll_send_to` sends to the address it is given, whatever peer the
/// socket is connected to.
async fn poll_send_to_goes_to_the_address_given(t: &mut Transcript) {
    let (peer, socket, addr) = udp_pair().await;
    let other = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let elsewhere = other.local_addr().unwrap();
    let mut mock = task::spawn(());
    t.note("the socket", socket.local_addr());
    socket.connect(addr).await.unwrap();
    settle().await;
    let polled = mock.enter(|cx, _| socket.poll_send_to(cx, b"hello", elsewhere));
    t.note("send to another than the peer", polled);
    let mut buf = [0; 8];
    let received = other.recv_from(&mut buf).await;
    t.note("the other receives", datagram(received, &buf));
    let received = soon(peer.recv_from(&mut buf)).await;
    let received = received.map(|received| datagram(received, &buf));
    t.note("the peer receives", received);
}

/// A socket starts with a type of service of zero, and tells the one it
/// was given. Linux keeps the low byte of it, and refuses none.
#[allow(deprecated)]
async fn tos_is_told_as_it_was_set(t: &mut Transcript) {
    let socket = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    t.note("at first", socket.tos_v4());
    t.note("set to 16", socket.set_tos_v4(16));
    t.note("then", socket.tos_v4());
    t.note("set to 255", socket.set_tos_v4(255));
    t.note("then", socket.tos_v4());
    t.note("set to 256 + 16", socket.set_tos_v4(256 + 16));
    t.note("then", socket.tos_v4());
    t.note("set by the old name", socket.set_tos(8));
    t.note("then, by the old name", socket.tos());
}

cases!(
    try_read_buf_appends_what_has_arrived,
    try_read_buf_reads_no_more_than_the_room_left,
    try_write_vectored_writes_its_slices_as_one_run,
    the_halves_of_a_stream_read_into_a_buffer_and_write_slices,
    try_io_runs_the_closure_only_when_ready,
    udp_try_io_hands_back_what_the_closure_returns,
    async_io_waits_until_the_stream_is_ready,
    udp_async_io_waits_again_when_the_closure_would_block,
    linger_is_told_as_it_was_set,
    a_zero_linger_resets_the_connection_on_drop,
    take_error_takes_a_reset_off_the_stream,
    udp_take_error_takes_a_refusal_off_the_socket,
    a_refusal_is_told_once_to_a_receive_or_a_peek_that_waits,
    poll_recv_and_the_receives_that_do_not_wait_miss_a_refusal,
    a_stream_goes_to_std_and_back,
    a_listener_goes_to_std_and_back,
    a_udp_socket_goes_to_std_and_back,
    udp_peek_leaves_the_datagram,
    peek_sender_tells_who_sent_the_first_datagram,
    the_peeks_that_do_not_wait,
    the_peeks_that_are_polled,
    recv_buf_appends_each_datagram,
    recv_buf_cuts_a_datagram_to_the_room_left,
    try_recv_buf_does_not_wait,
    poll_recv_waits_for_a_datagram,
    poll_recv_from_tells_the_sender,
    poll_recv_adds_to_what_the_buffer_holds,
    only_the_last_to_poll_a_receive_is_woken,
    poll_send_goes_to_the_connected_peer,
    poll_send_to_goes_to_the_address_given,
    tos_is_told_as_it_was_set,
);
