use super::*;
use std::future::poll_fn;
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use tokio::io::Interest;
use tokio_test::task;

/// To read or to write, whichever comes first.
const EITHER: Interest = Interest::READABLE.add(Interest::WRITABLE);

/// A socket on the loopback.
async fn bound() -> net::UdpSocket {
    net::UdpSocket::bind("127.0.0.1:0").await.unwrap()
}

/// Two sockets on the loopback, neither of them connected.
async fn pair() -> (net::UdpSocket, net::UdpSocket) {
    (bound().await, bound().await)
}

/// Shows what a receive came to as the datagram it left in `buf`, and who
/// sent it.
fn datagram<'a>(buf: &'a [u8]) -> impl Fn((usize, SocketAddr)) -> (Bytes<&'a [u8]>, SocketAddr) {
    move |(n, from)| (Bytes(&buf[..n]), from)
}

/// Whether what did not wait found the socket not ready.
fn would_block<T>(result: &io::Result<T>) -> bool {
    matches!(result, Err(error) if error.kind() == ErrorKind::WouldBlock)
}

/// A receive that does not wait would block on a socket that nothing was
/// sent to.
async fn nothing_to_receive_would_block(t: &mut Transcript) {
    let socket = bound().await;
    let mut buf = [0; 16];
    settle().await;
    t.note("try_recv", socket.try_recv(&mut buf));
    t.note("try_recv_from", socket.try_recv_from(&mut buf));
}

/// A receive that does not wait takes the datagram that has arrived,
/// `try_recv_from` with who sent it, and would block for another.
async fn a_receive_that_does_not_wait_tells_the_sender(t: &mut Transcript) {
    let (a, b) = pair().await;
    t.note("the sender", a.local_addr());
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    let mut buf = [0; 16];
    let received = b.try_recv_from(&mut buf);
    t.note("try_recv_from", received.map(datagram(&buf)));
    t.note("try_recv_from again", b.try_recv_from(&mut buf));
}

/// Each receive takes one datagram, whole, in the order they were sent,
/// until none is left.
async fn datagrams_are_received_whole_and_in_order(t: &mut Transcript) {
    let (a, b) = pair().await;
    let to = b.local_addr().unwrap();
    settle().await;
    for word in [&b"one"[..], b"two", b"three"] {
        t.note("try_send_to", a.try_send_to(word, to));
    }
    settle().await;
    let mut buf = [0; 16];
    for _ in 0..4 {
        let received = b.try_recv(&mut buf);
        t.note("try_recv", received.map(|n| Bytes(&buf[..n])));
    }
}

/// A receive that does not wait cuts a datagram to its buffer, and what did
/// not fit is gone: the next receive is of the next datagram.
async fn a_short_receive_drops_the_rest(t: &mut Transcript) {
    let (a, b) = pair().await;
    let to = b.local_addr().unwrap();
    t.note("the sender", a.local_addr());
    for word in [&b"0123456789"[..], b"abcdefghij", b"end"] {
        a.send_to(word, to).await.unwrap();
    }
    settle().await;
    let (mut short, mut buf) = ([0; 4], [0; 16]);
    let cut = b.try_recv(&mut short).map(|n| Bytes(&short[..n]));
    t.note("try_recv, into four bytes", cut);
    let cut = b.try_recv_from(&mut short).map(datagram(&short));
    t.note("try_recv_from, into four bytes", cut);
    let received = b.try_recv(&mut buf);
    t.note("try_recv", received.map(|n| Bytes(&buf[..n])));
    t.note("try_recv again", b.try_recv(&mut buf));
}

/// A datagram of no bytes is a datagram: the socket is readable, and the
/// receive is of nothing, from its sender.
async fn a_datagram_of_no_bytes_is_received(t: &mut Transcript) {
    let (a, b) = pair().await;
    let to = b.local_addr().unwrap();
    t.note("the sender", a.local_addr());
    settle().await;
    t.note("try_send_to", a.try_send_to(b"", to));
    settle().await;
    t.note("ready", b.ready(Interest::READABLE).await);
    let mut buf = [0; 16];
    let received = b.try_recv_from(&mut buf);
    t.note("try_recv_from", received.map(datagram(&buf)));
    t.note("try_recv_from again", b.try_recv_from(&mut buf));
}

/// A send that does not wait is on its way at once, from the address of
/// the socket.
async fn a_send_that_does_not_wait_reaches_the_peer(t: &mut Transcript) {
    let (a, b) = pair().await;
    let to = b.local_addr().unwrap();
    t.note("the sender", a.local_addr());
    settle().await;
    t.note("try_send_to", a.try_send_to(b"hello", to));
    let mut buf = [0; 16];
    let received = b.recv_from(&mut buf).await;
    t.note("recv_from", received.map(datagram(&buf)));
}

/// `try_send` on a socket that is not connected has nowhere to send to:
/// Linux fails it for want of a destination.
async fn a_send_with_no_peer_has_no_destination(t: &mut Transcript) {
    let socket = bound().await;
    settle().await;
    t.note("try_send", socket.try_send(b"hello"));
}

/// Tokio does not know a socket fresh from `bind` to be writable until its
/// runtime has polled for events: until then it would block a send, and has
/// a task wait to be woken.
async fn a_new_socket_would_block_a_send(t: &mut Transcript) {
    let (a, b) = pair().await;
    let to = b.local_addr().unwrap();
    let mut ready = task::spawn(poll_fn(|cx| a.poll_send_ready(cx)));
    // Nothing has waited yet, so the runtime has not polled.
    t.note("try_send_to", a.try_send_to(b"hello", to));
    t.note("poll_send_ready", ready.poll());
    settle().await;
    t.note("woken", ready.is_woken());
    t.note("poll_send_ready, then", ready.poll());
    t.note("try_send_to, then", a.try_send_to(b"hello", to));
}

/// What the system refuses of a send that does not wait is the error of
/// the send.
async fn a_send_that_cannot_be_made_says_why(t: &mut Transcript) {
    let (a, b) = pair().await;
    let (to, other_family) = (b.local_addr().unwrap(), "[::1]:9".parse().unwrap());
    settle().await;
    t.note("to another family", a.try_send_to(b"hello", other_family));
    t.note("of 70000 bytes", a.try_send_to(&[0; 70_000], to));
}

/// Once the runtime has polled for events, a socket that nothing was sent
/// to is ready to send, and not to receive, whichever way it is asked.
async fn a_socket_starts_writable_and_not_readable(t: &mut Transcript) {
    let socket = bound().await;
    settle().await;
    t.note("ready", socket.ready(EITHER).await);
    t.note("writable", soon(socket.writable()).await);
    let mut send = task::spawn(poll_fn(|cx| socket.poll_send_ready(cx)));
    t.note("poll_send_ready", send.poll());
    let mut recv = task::spawn(poll_fn(|cx| socket.poll_recv_ready(cx)));
    t.note("poll_recv_ready", recv.poll());
    t.note("readable", soon(socket.readable()).await);
}

/// A datagram that has arrived makes the socket readable, and `ready`
/// tells of the kinds of readiness it was asked for.
async fn a_datagram_makes_a_socket_readable(t: &mut Transcript) {
    let (a, b) = pair().await;
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    t.note("ready for either", b.ready(EITHER).await);
    t.note("ready to read", b.ready(Interest::READABLE).await);
    t.note("ready to write", b.ready(Interest::WRITABLE).await);
    t.note("readable", b.readable().await);
    let mut recv = task::spawn(poll_fn(|cx| b.poll_recv_ready(cx)));
    t.note("poll_recv_ready", recv.poll());
}

/// `readable` waits for a datagram: nothing else wakes it, and the
/// datagram does.
async fn readable_waits_for_a_datagram(t: &mut Transcript) {
    let (a, b) = pair().await;
    let mut readable = task::spawn(b.readable());
    t.note("before a datagram", readable.poll());
    settle().await;
    t.note("woken with nothing sent", readable.is_woken());
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    t.note("woken by a datagram", readable.is_woken());
    t.note("once it has arrived", readable.poll());
}

/// A datagram wakes every task that waits in `readable`.
async fn every_task_in_readable_is_woken(t: &mut Transcript) {
    let (a, b) = pair().await;
    let (mut first, mut last) = (task::spawn(b.readable()), task::spawn(b.readable()));
    t.note("the first waits", first.poll());
    t.note("the last waits", last.poll());
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    t.note("the first is woken", first.is_woken());
    t.note("the last is woken", last.is_woken());
    t.note("the first", first.poll());
    t.note("the last", last.poll());
}

/// `poll_recv_ready` keeps one waker, that of the task which polled last:
/// a datagram wakes that task, and no other.
async fn only_the_last_task_to_poll_is_woken(t: &mut Transcript) {
    let (a, b) = pair().await;
    let mut first = task::spawn(poll_fn(|cx| b.poll_recv_ready(cx)));
    let mut last = task::spawn(poll_fn(|cx| b.poll_recv_ready(cx)));
    t.note("the first polls", first.poll());
    t.note("the last polls", last.poll());
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    t.note("the first is woken", first.is_woken());
    t.note("the last is woken", last.is_woken());
    t.note("the last polls again", last.poll());
    t.note("the first polls again", first.poll());
}

/// Tokio charges `poll_send_ready` to the budget of the task that calls it:
/// a task that polls on and on is told to wait for once, ready or not.
async fn a_task_that_polls_on_and_on_is_told_to_wait(t: &mut Transcript) {
    let socket = bound().await;
    settle().await;
    let mut ready = task::spawn(poll_fn(|cx| socket.poll_send_ready(cx)));
    t.note("poll_send_ready", ready.poll());
    let told = (0..1000).any(|_| ready.poll().is_pending());
    t.note("told to wait, in a thousand more", told);
    settle().await;
    t.note("woken", ready.is_woken());
    t.note("poll_send_ready, then", ready.poll());
}

/// Tokio wakes a task for what it waits for: a datagram is no error, and
/// leaves a task that waits for one asleep.
async fn a_datagram_wakes_no_wait_for_an_error(t: &mut Transcript) {
    let (a, b) = pair().await;
    let mut error = task::spawn(b.ready(Interest::ERROR));
    t.note("a wait for an error", error.poll());
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    t.note("woken", error.is_woken());
    t.note("the wait", error.poll());
}

/// Tokio keeps a socket readable until a receive would block: with its only
/// datagram received it is readable still, until a receive finds nothing.
async fn readiness_outlives_the_datagram(t: &mut Transcript) {
    let (a, b) = pair().await;
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    let mut buf = [0; 16];
    let received = b.recv(&mut buf).await;
    t.note("recv", received.map(|n| Bytes(&buf[..n])));
    t.note("ready", soon(b.ready(Interest::READABLE)).await);
    t.note("try_recv", b.try_recv(&mut buf));
    t.note("ready, after that", soon(b.ready(Interest::READABLE)).await);
}

/// A wait that was woken returns, even when the readiness is gone by
/// then: with nothing in the set. A caller has to look, and wait again.
async fn a_woken_wait_may_find_nothing_ready(t: &mut Transcript) {
    let (a, b) = pair().await;
    let mut ready = task::spawn(b.ready(Interest::READABLE));
    t.note("before a datagram", ready.poll());
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    t.note("woken", ready.is_woken());
    let mut buf = [0; 16];
    let received = b.try_recv(&mut buf);
    t.note("try_recv", received.map(|n| Bytes(&buf[..n])));
    t.note("try_recv again", b.try_recv(&mut buf));
    t.note("once the datagram is taken", ready.poll());
}

/// A peek shows as much of the datagram as its buffer holds, and leaves all
/// of it: for the next peek, and for the receive.
async fn a_peek_leaves_the_datagram(t: &mut Transcript) {
    let (a, b) = pair().await;
    let to = b.local_addr().unwrap();
    t.note("the sender", a.local_addr());
    a.send_to(b"0123456789", to).await.unwrap();
    let (mut short, mut buf) = ([0; 4], [0; 16]);
    let peeked = b.peek_from(&mut short).await;
    t.note("peek_from, into four bytes", peeked.map(datagram(&short)));
    let peeked = b.peek_from(&mut buf).await;
    t.note("peek_from", peeked.map(datagram(&buf)));
    let received = b.try_recv_from(&mut buf);
    t.note("try_recv_from", received.map(datagram(&buf)));
    t.note("try_recv_from again", b.try_recv_from(&mut buf));
}

/// A peek waits for a datagram as a receive does, and is woken by it.
async fn a_peek_waits_for_a_datagram(t: &mut Transcript) {
    let (a, b) = pair().await;
    t.note("the sender", a.local_addr());
    let mut buf = [0; 16];
    let mut peek = task::spawn(b.peek_from(&mut buf));
    t.note("before a datagram", peek.poll());
    a.send_to(b"hello", b.local_addr().unwrap()).await.unwrap();
    settle().await;
    t.note("woken", peek.is_woken());
    let peeked = peek.poll();
    drop(peek);
    t.note("once it has arrived", peeked.map_ok(datagram(&buf)));
}

/// The loop that the documentation of `try_recv_from` has: wait until the
/// socket is readable, try, and wait again if that would block.
async fn the_documented_loop_to_receive(t: &mut Transcript) {
    let (a, b) = pair().await;
    t.note("the sender", a.local_addr());
    let mut buf = [0; 16];
    let receiving = async {
        loop {
            b.readable().await?;
            let received = b.try_recv_from(&mut buf);
            if !would_block(&received) {
                break received;
            }
        }
    };
    let sending = async {
        settle().await;
        a.send_to(b"hello", b.local_addr().unwrap()).await
    };
    let (received, sent) = tokio::join!(receiving, sending);
    t.note("sent", sent);
    t.note("received", received.map(datagram(&buf)));
}

/// The loop that the documentation of `try_send` has, on a new socket: wait
/// until it is writable, try, and wait again if that would block.
async fn the_documented_loop_to_send(t: &mut Transcript) {
    let (a, b) = pair().await;
    t.note("the sender", a.local_addr());
    a.connect(b.local_addr().unwrap()).await.unwrap();
    let sent = loop {
        a.writable().await.unwrap();
        let sent = a.try_send(b"hello");
        if !would_block(&sent) {
            break sent;
        }
    };
    t.note("sent", sent);
    let mut buf = [0; 16];
    let received = b.recv_from(&mut buf).await;
    t.note("received", received.map(datagram(&buf)));
}

/// The loop that the documentation of `ready` has: one task sends and
/// receives on a socket, each when `ready` says that it can.
async fn the_documented_loop_over_ready(t: &mut Transcript) {
    let (a, b) = pair().await;
    a.connect(b.local_addr().unwrap()).await.unwrap();
    let echoing = async {
        let mut buf = [0; 16];
        let (n, from) = b.recv_from(&mut buf).await?;
        b.send_to(&buf[..n], from).await
    };
    let mut buf = [0; 16];
    let asking = async {
        let mut interest = EITHER;
        loop {
            let ready = a.ready(interest).await?;
            if ready.is_writable() {
                let sent = a.try_send(b"ping");
                if !would_block(&sent) {
                    sent?;
                    interest = Interest::READABLE;
                }
            }
            if ready.is_readable() {
                let received = a.try_recv(&mut buf);
                if !would_block(&received) {
                    break received;
                }
            }
        }
    };
    let (echoed, answer) = tokio::join!(echoing, asking);
    t.note("the peer echoed", echoed);
    t.note("the answer", answer.map(|n| Bytes(&buf[..n])));
}

/// A refusal is an error of the connected socket that sent the datagram: a
/// wait for one is woken, writing shows as closed, and the next send fails.
async fn a_refusal_wakes_a_wait_for_an_error(t: &mut Transcript) {
    let (socket, gone) = pair().await;
    socket.connect(gone.local_addr().unwrap()).await.unwrap();
    drop(gone);
    settle().await;
    let mut error = task::spawn(socket.ready(Interest::ERROR));
    t.note("a wait for an error", error.poll());
    t.note("try_send", socket.try_send(b"hello"));
    settle().await;
    t.note("woken", error.is_woken());
    t.note("the wait", error.poll());
    t.note("ready to write", socket.ready(Interest::WRITABLE).await);
    t.note("try_recv", socket.try_recv(&mut [0; 16]));
    t.note("try_send again", socket.try_send(b"hello"));
}

/// A socket that is not connected hears nothing of a datagram that was
/// refused: no error is there to wait for, and its sends go on.
async fn an_unconnected_socket_hears_of_no_refusal(t: &mut Transcript) {
    let (socket, gone) = pair().await;
    let to = gone.local_addr().unwrap();
    drop(gone);
    settle().await;
    let mut error = task::spawn(socket.ready(Interest::ERROR));
    t.note("a wait for an error", error.poll());
    t.note("try_send_to", socket.try_send_to(b"hello", to));
    settle().await;
    t.note("woken", error.is_woken());
    t.note("the wait", error.poll());
    t.note("ready to write", socket.ready(Interest::WRITABLE).await);
    t.note("try_recv_from", socket.try_recv_from(&mut [0; 16]));
    t.note("try_send_to again", socket.try_send_to(b"hello", to));
}

cases!(
    nothing_to_receive_would_block,
    a_receive_that_does_not_wait_tells_the_sender,
    datagrams_are_received_whole_and_in_order,
    a_short_receive_drops_the_rest,
    a_datagram_of_no_bytes_is_received,
    a_send_that_does_not_wait_reaches_the_peer,
    a_send_with_no_peer_has_no_destination,
    a_new_socket_would_block_a_send,
    a_send_that_cannot_be_made_says_why,
    a_socket_starts_writable_and_not_readable,
    a_datagram_makes_a_socket_readable,
    readable_waits_for_a_datagram,
    every_task_in_readable_is_woken,
    only_the_last_task_to_poll_is_woken,
    a_task_that_polls_on_and_on_is_told_to_wait,
    a_datagram_wakes_no_wait_for_an_error,
    readiness_outlives_the_datagram,
    a_woken_wait_may_find_nothing_ready,
    a_peek_leaves_the_datagram,
    a_peek_waits_for_a_datagram,
    the_documented_loop_to_receive,
    the_documented_loop_to_send,
    the_documented_loop_over_ready,
    a_refusal_wakes_a_wait_for_an_error,
    an_unconnected_socket_hears_of_no_refusal,
);
