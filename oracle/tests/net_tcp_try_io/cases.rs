use super::*;
use std::future::poll_fn;
use std::io::{ErrorKind, IoSliceMut, Result};
use tokio::io::{AsyncReadExt, AsyncWriteExt, Interest};
use tokio_test::task;

/// To read or to write, whichever the stream is ready for.
const EITHER: Interest = Interest::READABLE.add(Interest::WRITABLE);

/// How long the bytes of [`pattern`] go before they repeat.
const PERIOD: usize = 251;

/// Bytes that tell where in a stream they are, for a reader to tell if any
/// went missing.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|at| (at % PERIOD) as u8).collect()
}

/// What a read that does not wait finds, as the bytes it read.
fn try_read(stream: &net::TcpStream) -> Result<Bytes<Vec<u8>>> {
    let mut buf = [0; 16];
    let read = stream.try_read(&mut buf);
    read.map(|n| Bytes(buf[..n].to_vec()))
}

/// What a vectored read that does not wait finds, as the bytes it put into
/// each of three buffers.
fn try_read_vectored(stream: &net::TcpStream) -> Result<[Bytes<Vec<u8>>; 3]> {
    let (mut first, mut second, mut third) = ([0; 4], [0; 4], [0; 8]);
    let bufs = [&mut first[..], &mut second[..], &mut third[..]];
    let mut left = stream.try_read_vectored(&mut bufs.map(IoSliceMut::new))?;
    let mut filled = |buf: &[u8]| {
        let len = left.min(buf.len());
        left -= len;
        Bytes(buf[..len].to_vec())
    };
    Ok([filled(&first), filled(&second), filled(&third)])
}

/// What a write that does not wait takes, as the bytes it took.
fn try_write<'a>(stream: &net::TcpStream, bytes: &'a [u8]) -> Result<Bytes<&'a [u8]>> {
    let written = stream.try_write(bytes);
    written.map(|n| Bytes(&bytes[..n]))
}

/// Writes [`pattern`] to a stream that nobody reads until it takes no more
/// and stays that way. Returns how much it took, which is up to the system.
async fn fill(stream: &net::TcpStream) -> usize {
    let chunk = 1 << 16;
    let bytes = pattern(chunk + PERIOD);
    let mut held = 0;
    settle().await;
    loop {
        match stream.try_write(&bytes[held % PERIOD..][..chunk]) {
            Ok(written) => held += written,
            // Room may still open up, as what was written moves on to the
            // peer: the stream is full when it does not.
            Err(error) if error.kind() == ErrorKind::WouldBlock => {
                if soon(stream.writable()).await.is_pending() {
                    return held;
                }
            }
            Err(error) => panic!("filling a stream: {error}"),
        }
    }
}

/// An end of a connection that was reset: its peer dropped with data
/// unread.
async fn reset() -> net::TcpStream {
    let (mut client, server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    client
}

/// The loop that the documentation of `readable` has, to the end of the
/// stream: wait, try, and wait again if that would block.
async fn read_loop(stream: &net::TcpStream) -> Result<Vec<u8>> {
    let (mut read, mut buf) = (Vec::new(), [0; 4]);
    loop {
        stream.readable().await?;
        match stream.try_read(&mut buf) {
            Ok(0) => return Ok(read),
            Ok(n) => read.extend_from_slice(&buf[..n]),
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
}

/// The loop that the documentation of `writable` has, for all of `bytes`.
async fn write_loop(stream: &net::TcpStream, mut bytes: &[u8]) -> Result<()> {
    while !bytes.is_empty() {
        stream.writable().await?;
        match stream.try_write(bytes) {
            Ok(written) => bytes = &bytes[written..],
            Err(error) if error.kind() == ErrorKind::WouldBlock => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// `try_read` takes what has arrived, and would block before and after.
async fn try_read_finds_only_what_has_arrived(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    settle().await;
    t.note("before anything is sent", try_read(&client));
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("once it has arrived", try_read(&client));
    t.note("after that", try_read(&client));
}

/// `try_read_vectored` fills its buffers one after the other, as far as
/// what has arrived goes.
async fn try_read_vectored_fills_its_buffers_in_order(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    settle().await;
    t.note("before anything is sent", try_read_vectored(&client));
    server.write_all(b"hello world").await.unwrap();
    settle().await;
    t.note("once it has arrived", try_read_vectored(&client));
    t.note("after that", try_read_vectored(&client));
}

/// `try_read` takes no more than its buffer holds, and leaves the rest for
/// the reads that follow.
async fn try_read_leaves_what_its_buffer_cannot_hold(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"hello world").await.unwrap();
    settle().await;
    let mut buf = [0; 4];
    for label in ["try_read", "try_read, again", "and again", "after that"] {
        let read = client.try_read(&mut buf);
        t.note(label, read.map(|n| Bytes(buf[..n].to_vec())));
    }
}

/// A `try_read` into an empty buffer asks the socket all the same: it reads
/// nothing where there are bytes, and would block where there are none.
async fn try_read_into_an_empty_buffer(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    settle().await;
    t.note("before anything is sent", client.try_read(&mut []));
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("once it has arrived", client.try_read(&mut []));
    t.note("what has arrived", try_read(&client));
    t.note("once that is taken", client.try_read(&mut []));
}

/// A vectored read into no buffers never gets to the socket: Linux answers
/// it with nothing read. So it is `Ok(0)` for as long as tokio takes the
/// stream to be readable, bytes or no bytes.
async fn try_read_vectored_into_no_buffers(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    settle().await;
    t.note("before anything is sent", client.try_read_vectored(&mut []));
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("once it has arrived", client.try_read_vectored(&mut []));
    t.note("what has arrived", try_read(&client));
    t.note("once that is taken", client.try_read_vectored(&mut []));
    t.note("a read that would block", try_read(&client));
    t.note("after that", client.try_read_vectored(&mut []));
}

/// The end of the stream shows while there are bytes yet to read, and once
/// it is reached every read finds it again: it never uses the readiness up.
async fn the_end_of_the_stream_is_found_again_and_again(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"bye").await.unwrap();
    server.shutdown().await.unwrap();
    settle().await;
    t.note("ready", soon(client.ready(Interest::READABLE)).await);
    t.note("try_read", try_read(&client));
    let mut buf = [0; 16];
    t.note("try_read, at the end", client.try_read(&mut buf));
    t.note("try_read, again", client.try_read(&mut buf));
    let mut bufs = [IoSliceMut::new(&mut buf)];
    t.note("try_read_vectored", client.try_read_vectored(&mut bufs));
    t.note("readable", soon(client.readable()).await);
    let mut poll = task::spawn(poll_fn(|cx| client.poll_read_ready(cx)));
    t.note("poll_read_ready", poll.poll());
}

/// A stream is writable from the start, and what `try_write` takes is what
/// the peer reads. A write of nothing takes nothing.
async fn try_write_reaches_the_peer(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    settle().await;
    t.note("writable", soon(client.writable()).await);
    t.note("try_write", try_write(&client, b"hello"));
    t.note("try_write, of nothing", try_write(&client, b""));
    settle().await;
    t.note("the peer finds", try_read(&server));
    t.note("and no more", try_read(&server));
}

/// A stream whose peer does not read fills up: a write would block then, even
/// a write of nothing, and the stream is not writable, however it is asked.
async fn a_full_stream_would_block_a_write(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    fill(&client).await;
    t.note("try_write", try_write(&client, b"hello"));
    t.note("try_write, of nothing", try_write(&client, b""));
    t.note("writable", soon(client.writable()).await);
    let mut poll = task::spawn(poll_fn(|cx| client.poll_write_ready(cx)));
    t.note("poll_write_ready", poll.poll());
    t.note("ready", soon(client.ready(EITHER)).await);
}

/// `try_write` takes the part of its bytes that the stream has room for,
/// and that part is what the peer reads.
async fn try_write_takes_only_what_fits(t: &mut Transcript) {
    // A stream that was drained holds more than it did, by as much as the
    // system lets its buffers grow. What a new one holds is measured on a
    // twin, which stays full.
    let (twin, _unread) = tcp_pair().await;
    let held = fill(&twin).await;
    let (client, mut server) = tcp_pair().await;
    settle().await;
    let bytes = pattern(2 * held);
    let written = client.try_write(&bytes);
    let partly = written.as_ref().map(|n| (1..bytes.len()).contains(n));
    t.note("try_write takes a part", partly);
    let mut part = vec![0; written.unwrap_or(0)];
    let read = server.read_exact(&mut part).await;
    t.note("the peer reads that part", read.map(|n| part == bytes[..n]));
    settle().await;
    t.note("and no more", try_read(&server));
}

/// A peer that is gone takes one more write, and answers it with a reset.
/// From then on writing is a broken pipe, and reading finds the end still.
async fn a_peer_that_is_gone_breaks_the_pipe(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    drop(server);
    settle().await;
    t.note("try_write", try_write(&client, b"hello"));
    settle().await;
    t.note("try_write, again", try_write(&client, b"hello"));
    t.note("try_read", client.try_read(&mut [0; 16]));
    t.note("ready", soon(client.ready(EITHER)).await);
    t.note("for an error", soon(client.ready(Interest::ERROR)).await);
}

/// `readable` waits for bytes, and every task that waits is woken by them.
async fn readable_wakes_every_task_that_waits(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let mut first = task::spawn(client.readable());
    let mut last = task::spawn(client.readable());
    t.note("the first waits", first.poll());
    t.note("the last waits", last.poll());
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken", (first.is_woken(), last.is_woken()));
    t.note("the first", first.poll());
    t.note("the last", last.poll());
}

/// The end of the stream wakes a task that waits to read, as bytes would,
/// and the task finds the stream readable and closed for reading.
async fn the_end_of_the_stream_wakes_a_task_that_waits_to_read(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let mut ready = task::spawn(client.ready(Interest::READABLE));
    let mut poll = task::spawn(poll_fn(|cx| client.poll_read_ready(cx)));
    t.note("ready", ready.poll());
    t.note("poll_read_ready", poll.poll());
    server.shutdown().await.unwrap();
    settle().await;
    t.note("woken", (ready.is_woken(), poll.is_woken()));
    t.note("ready, after that", ready.poll());
    t.note("poll_read_ready, after that", poll.poll());
}

/// Waiting in `readable` and reading with `try_read`, as the documentation
/// has it, collects all that the peer sends, to the end of the stream.
async fn the_documented_read_loop(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let sending = async {
        for part in [&b"one, "[..], b"two, ", b"three"] {
            server.write_all(part).await?;
            settle().await;
        }
        server.shutdown().await
    };
    let (sent, read) = tokio::join!(sending, read_loop(&client));
    t.note("sent", sent);
    t.note("read", read.map(Bytes));
}

/// Waiting in `writable` and writing with `try_write`, as the documentation
/// has it, gets more through than a stream holds at once.
async fn the_documented_write_loop(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (bytes, mut read) = (pattern(4 << 20), Vec::new());
    let sending = async {
        write_loop(&client, &bytes).await?;
        client.shutdown().await
    };
    let (sent, reached) = tokio::join!(sending, server.read_to_end(&mut read));
    t.note("sent", sent);
    t.note("the peer reads to the end", reached);
    t.note("what it read is what was sent", read == bytes);
}

/// Tokio keeps a stream readable until a read finds nothing: with all the
/// bytes read it is readable still, and the read that would block ends that.
async fn readiness_outlives_the_bytes(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let poll_read_ready = || task::spawn(poll_fn(|cx| client.poll_read_ready(cx))).poll();
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("try_read", try_read(&client));
    t.note("readable", soon(client.readable()).await);
    t.note("poll_read_ready", poll_read_ready());
    t.note("ready", soon(client.ready(EITHER)).await);
    t.note("try_read, again", try_read(&client));
    t.note("readable, after that", soon(client.readable()).await);
    t.note("poll_read_ready, after that", poll_read_ready());
    t.note("ready, after that", soon(client.ready(EITHER)).await);
}

/// A `read` that leaves room in its buffer has found all there was, and
/// tokio takes the stream to be readable no longer. A `read` that fills its
/// buffer leaves the stream readable, bytes or no bytes.
async fn a_read_that_comes_up_short_ends_the_readiness(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let mut buf = [0; 16];
    server.write_all(b"hello").await.unwrap();
    settle().await;
    let read = client.read(&mut buf[..5]).await;
    let filled = read.map(|n| Bytes(buf[..n].to_vec()));
    t.note("a read that fills its buffer", filled);
    t.note("readable", soon(client.readable()).await);
    server.write_all(b"world").await.unwrap();
    settle().await;
    let read = client.read(&mut buf).await;
    let short = read.map(|n| Bytes(buf[..n].to_vec()));
    t.note("a read with room to spare", short);
    t.note("readable, after that", soon(client.readable()).await);
}

/// Tokio takes a stream that was just accepted to be readable, bytes or no
/// bytes, until a read would block. The end that connected is not readable.
/// That is tokio from 1.54 on: before it, neither end was readable.
async fn an_accepted_stream_is_taken_to_be_readable(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    settle().await;
    t.note("the connecting end", soon(client.ready(EITHER)).await);
    t.note("the accepted end", soon(server.ready(EITHER)).await);
    t.note("readable", soon(server.readable()).await);
    t.note("try_read", try_read(&server));
    t.note("readable, after that", soon(server.readable()).await);
    t.note("ready, after that", soon(server.ready(EITHER)).await);
}

/// Tokio charges `poll_write_ready` to the budget of the task that calls it:
/// a task that polls on and on is told to wait for once, writable or not.
async fn a_task_that_polls_on_and_on_is_told_to_wait(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    settle().await;
    let mut ready = task::spawn(poll_fn(|cx| client.poll_write_ready(cx)));
    t.note("poll_write_ready", ready.poll());
    let told = (0..1000).any(|_| ready.poll().is_pending());
    t.note("told to wait, in a thousand more", told);
    settle().await;
    t.note("woken", ready.is_woken());
    t.note("poll_write_ready, then", ready.poll());
}

/// `ready` waits for any of the kinds of readiness it is asked for, and
/// tells which of them the stream has.
async fn ready_tells_only_what_it_was_asked_for(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("to read or to write", soon(client.ready(EITHER)).await);
    t.note("to read", soon(client.ready(Interest::READABLE)).await);
    t.note("to write", soon(client.ready(Interest::WRITABLE)).await);
    t.note("for an error", soon(client.ready(Interest::ERROR)).await);
}

/// A wait in `ready` for either kind ends with the first to come, and tells
/// of that kind alone: bytes end one on a stream that is full.
async fn a_wait_for_either_ends_with_the_first_to_come(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    fill(&client).await;
    let mut ready = task::spawn(client.ready(EITHER));
    t.note("full, with nothing to read", ready.poll());
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken by bytes", ready.is_woken());
    t.note("after the bytes", ready.poll());
}

/// A peer that shut down has closed the stream for reading only: what we write
/// still reaches it. Closed for writing takes our own shutdown as well.
async fn ready_after_the_peer_shut_down(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    server.shutdown().await.unwrap();
    settle().await;
    t.note("to read or to write", soon(client.ready(EITHER)).await);
    t.note("to read", soon(client.ready(Interest::READABLE)).await);
    t.note("to write", soon(client.ready(Interest::WRITABLE)).await);
    t.note("try_write", try_write(&client, b"hello"));
    settle().await;
    t.note("the peer finds", try_read(&server));
    client.shutdown().await.unwrap();
    settle().await;
    t.note("once we shut down too", soon(client.ready(EITHER)).await);
}

/// A reset makes a stream ready in every way: to read and to write, closed
/// both ways, and in error for a task that asks.
async fn ready_after_a_reset(t: &mut Transcript) {
    let client = reset().await;
    t.note("to read or to write", soon(client.ready(EITHER)).await);
    t.note("to read", soon(client.ready(Interest::READABLE)).await);
    t.note("to write", soon(client.ready(Interest::WRITABLE)).await);
    t.note("for an error", soon(client.ready(Interest::ERROR)).await);
}

/// A reset is the error of the first read after it. From then on a read
/// finds the end of the stream, and a write a broken pipe.
async fn try_read_tells_of_a_reset_once(t: &mut Transcript) {
    let client = reset().await;
    let mut buf = [0; 16];
    t.note("try_read", client.try_read(&mut buf));
    t.note("try_read, again", client.try_read(&mut buf));
    t.note("try_write", try_write(&client, b"hello"));
}

/// A reset wakes a task that waits for room in a full stream. It is the error
/// of the first write after it, and later writes find a broken pipe.
async fn a_reset_wakes_a_task_that_waits_for_room(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    fill(&client).await;
    let mut writable = task::spawn(client.writable());
    t.note("writable", writable.poll());
    // The peer has read none of what fills the stream.
    drop(server);
    settle().await;
    t.note("woken", writable.is_woken());
    t.note("writable, after the reset", writable.poll());
    t.note("try_write", try_write(&client, b"hello"));
    t.note("try_write, again", try_write(&client, b"hello"));
}

/// Once the peer has read what a full stream held, the tasks that wait for
/// room are woken, and a write goes through.
async fn a_full_stream_is_writable_once_the_peer_drains(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let mut held = vec![0; fill(&client).await];
    let mut writable = task::spawn(client.writable());
    let mut poll = task::spawn(poll_fn(|cx| client.poll_write_ready(cx)));
    t.note("writable", writable.poll());
    t.note("poll_write_ready", poll.poll());
    let read = server.read_exact(&mut held).await;
    let intact = read.map(|n| held == pattern(n));
    t.note("the peer reads what the stream held", intact);
    settle().await;
    t.note("woken", (writable.is_woken(), poll.is_woken()));
    t.note("writable, after that", writable.poll());
    t.note("poll_write_ready, after that", poll.poll());
    t.note("try_write", try_write(&client, b"hello"));
}

/// A full stream is not writable again for every byte that the peer reads:
/// that takes more room than one byte makes.
async fn one_byte_read_leaves_a_full_stream_full(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    fill(&client).await;
    t.note("the peer reads a byte", server.read_u8().await.map(drop));
    t.note("writable", soon(client.writable()).await);
    t.note("try_write", try_write(&client, b"hello"));
}

/// `poll_read_ready` keeps one waker, that of the task which polled last:
/// bytes wake that task, and not one that polled before it.
async fn poll_read_ready_wakes_its_last_caller_only(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let mut first = task::spawn(poll_fn(|cx| client.poll_read_ready(cx)));
    let mut last = task::spawn(poll_fn(|cx| client.poll_read_ready(cx)));
    t.note("the first polls", first.poll());
    t.note("the last polls", last.poll());
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken", (first.is_woken(), last.is_woken()));
    t.note("the last polls again", last.poll());
}

/// A wait that was woken returns, even when a read has used the readiness
/// up since: `ready` then tells of nothing, as its documentation warns.
async fn a_woken_wait_may_find_nothing_ready(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let mut ready = task::spawn(client.ready(Interest::READABLE));
    t.note("before anything is sent", ready.poll());
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken", ready.is_woken());
    t.note("try_read", try_read(&client));
    t.note("try_read, again", try_read(&client));
    t.note("once the bytes are taken", ready.poll());
}

/// Shutting down a full stream makes it writable, for a write to find the
/// broken pipe instead of waiting for room.
async fn shutdown_makes_a_full_stream_writable(t: &mut Transcript) {
    let (mut client, _server) = tcp_pair().await;
    fill(&client).await;
    t.note("writable", soon(client.writable()).await);
    t.note("shutdown", client.shutdown().await);
    settle().await;
    t.note("writable, after that", soon(client.writable()).await);
    t.note("ready", soon(client.ready(EITHER)).await);
    t.note("try_write", try_write(&client, b"hello"));
}

/// A task that waits in `ready` for an error is woken by one, and left alone
/// by the bytes that wake a reader.
async fn only_an_error_wakes_a_task_that_waits_for_one(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    let mut error = task::spawn(client.ready(Interest::ERROR));
    t.note("at first", error.poll());
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken by bytes", error.is_woken());
    t.note("after the bytes", error.poll());
    // The peer has not read what was sent to it.
    drop(server);
    settle().await;
    t.note("woken by a reset", error.is_woken());
    t.note("after the reset", error.poll());
}

cases!(
    try_read_finds_only_what_has_arrived,
    try_read_vectored_fills_its_buffers_in_order,
    try_read_leaves_what_its_buffer_cannot_hold,
    try_read_into_an_empty_buffer,
    try_read_vectored_into_no_buffers,
    the_end_of_the_stream_is_found_again_and_again,
    try_write_reaches_the_peer,
    a_full_stream_would_block_a_write,
    try_write_takes_only_what_fits,
    a_peer_that_is_gone_breaks_the_pipe,
    readable_wakes_every_task_that_waits,
    the_end_of_the_stream_wakes_a_task_that_waits_to_read,
    the_documented_read_loop,
    the_documented_write_loop,
    readiness_outlives_the_bytes,
    a_read_that_comes_up_short_ends_the_readiness,
    an_accepted_stream_is_taken_to_be_readable,
    a_task_that_polls_on_and_on_is_told_to_wait,
    ready_tells_only_what_it_was_asked_for,
    a_wait_for_either_ends_with_the_first_to_come,
    ready_after_the_peer_shut_down,
    ready_after_a_reset,
    try_read_tells_of_a_reset_once,
    a_reset_wakes_a_task_that_waits_for_room,
    a_full_stream_is_writable_once_the_peer_drains,
    one_byte_read_leaves_a_full_stream_full,
    poll_read_ready_wakes_its_last_caller_only,
    a_woken_wait_may_find_nothing_ready,
    shutdown_makes_a_full_stream_writable,
    only_an_error_wakes_a_task_that_waits_for_one,
);
