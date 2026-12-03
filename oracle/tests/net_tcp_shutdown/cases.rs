use super::*;
use std::io;
use std::ops::Range;
use std::task::Poll;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_test::task;

/// The bytes at `range` of a stream whose every byte tells where it
/// belongs: a stream that lost some of them is another.
fn patterned(range: Range<usize>) -> Vec<u8> {
    range.map(|at| (at % 251) as u8).collect()
}

/// Fills a connection that nobody reads from: writes until a write has to
/// wait, and returns how much the connection took.
async fn fill(stream: &mut net::TcpStream) -> usize {
    let mut taken = 0;
    loop {
        let chunk = patterned(taken..taken + (1 << 16));
        match soon(stream.write(&chunk)).await {
            Poll::Ready(wrote) => taken += wrote.unwrap(),
            Poll::Pending => return taken,
        }
    }
}

/// An end of a connection that was reset: its peer dropped with data
/// unread.
async fn reset_stream() -> net::TcpStream {
    let (mut client, server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    client
}

/// Writes without end: to the error that ends it.
async fn flood(stream: &mut net::TcpStream) -> io::Error {
    let chunk = vec![0; 1 << 16];
    loop {
        if let Err(error) = stream.write_all(&chunk).await {
            return error;
        }
    }
}

/// A shutdown ends the stream for the peer, after what was written.
async fn shutdown_ends_the_stream_for_the_peer(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"hello").await.unwrap();
    t.note("shutdown", client.shutdown().await);
    let mut all = Vec::new();
    let read = server.read_to_end(&mut all).await;
    t.note("the peer reads to the end", read.map(|_| Bytes(&all)));
}

/// A shutdown loses nothing that was written before it, however much of it
/// the peer has yet to read: megabytes arrive whole, and then the end.
async fn all_that_was_written_arrives_before_a_shutdown(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let sent = patterned(0..4 << 20);
    let mut all = Vec::new();
    let write = async {
        client.write_all(&sent).await?;
        client.shutdown().await
    };
    let (wrote, read) = tokio::join!(write, server.read_to_end(&mut all));
    t.note("write and shut down", wrote);
    t.note("the peer reads to the end", read.map(|_| Bytes(&all)));
}

/// A shutdown closes one direction only: the peer reads the end and can
/// still write, and what it writes is read.
async fn a_half_closed_stream_still_reads(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.shutdown().await.unwrap();
    let mut buf = [0; 16];
    t.note("the peer reads", server.read(&mut buf).await);
    let waiting = soon(client.read(&mut buf)).await;
    t.note("a read with nothing sent", waiting);
    t.note("the peer writes", server.write_all(b"reply").await);
    let mut reply = [0; 5];
    let read = client.read_exact(&mut reply).await;
    t.note("read", read.map(|_| Bytes(reply)));
    drop(server);
    t.note("read once the peer dropped", client.read(&mut buf).await);
}

/// After a shutdown every write is a broken pipe, and a flush has nothing
/// to do.
async fn a_write_after_shutdown_is_a_broken_pipe(t: &mut Transcript) {
    let (mut client, _server) = tcp_pair().await;
    client.shutdown().await.unwrap();
    t.note("write", client.write(b"x").await);
    t.note("write_all", client.write_all(b"x").await);
    settle().await;
    t.note("a write that does not wait", client.try_write(b"x"));
    t.note("flush", client.flush().await);
}

/// Shutting down again is no error, and neither is it once the peer has
/// closed too.
async fn shutdown_twice_is_no_error(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    t.note("shutdown", client.shutdown().await);
    t.note("shutdown again", client.shutdown().await);
    drop(server);
    settle().await;
    t.note("shutdown once the peer dropped", client.shutdown().await);
}

/// A peer that shut down still reads: what is written to it arrives.
async fn writes_to_a_peer_that_shut_down_arrive(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    server.shutdown().await.unwrap();
    settle().await;
    t.note("the first write", client.write_all(b"one").await);
    settle().await;
    t.note("the second write", client.write_all(b"two").await);
    t.note("shutdown", client.shutdown().await);
    let mut all = Vec::new();
    let read = server.read_to_end(&mut all).await;
    t.note("the peer reads to the end", read.map(|_| Bytes(&all)));
}

/// Once the peer dropped, every read finds the end of the stream, however
/// often and however it reads.
async fn the_end_is_read_again_and_again(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    drop(client);
    let mut buf = [0; 16];
    t.note("read", server.read(&mut buf).await);
    t.note("read again", server.read(&mut buf).await);
    settle().await;
    t.note("a read that does not wait", server.try_read(&mut buf));
    t.note("peek", server.peek(&mut buf).await);
    t.note("read after those", server.read(&mut buf).await);
}

/// Dropping a stream loses nothing that was written, however much of it
/// the peer has yet to read: all of it arrives, and then the end.
async fn a_drop_loses_nothing_that_was_written(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let taken = fill(&mut server).await;
    drop(server);
    let mut all = Vec::new();
    let read = client.read_to_end(&mut all).await;
    let whole = read.map(|_| all == patterned(0..taken));
    t.note("the peer reads all that was written", whole);
}

/// The end of a stream is not data: a peer that drops without reading it
/// closes the connection as if it had.
async fn an_unread_end_is_no_unread_data(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    client.shutdown().await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    let mut buf = [0; 16];
    t.note("read", client.read(&mut buf).await);
}

/// A read that is waiting when the peer drops is woken, and finds the end
/// of the stream.
async fn a_waiting_read_is_woken_by_the_peer_dropping(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let mut buf = [0; 16];
    let mut reading = task::spawn(client.read(&mut buf));
    t.note("a read with nothing sent", reading.poll());
    drop(server);
    settle().await;
    t.note("woken", reading.is_woken());
    t.note("the read", reading.poll());
}

/// A peer that dropped answers the first write with a reset, which breaks
/// the pipe: later writes fail, and a read still finds the end.
async fn writes_to_a_peer_that_dropped_break_the_pipe(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    drop(server);
    settle().await;
    t.note("the first write", client.write_all(b"one").await);
    settle().await;
    t.note("the second write", client.write_all(b"two").await);
    t.note("the third write", client.write_all(b"three").await);
    let mut buf = [0; 16];
    t.note("read", client.read(&mut buf).await);
}

/// A long write to a peer that dropped breaks off as a broken pipe: its
/// first bytes draw the reset that ends it.
async fn a_long_write_to_a_peer_that_dropped_breaks_off(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    drop(server);
    settle().await;
    t.note("a write without end", flood(&mut client).await);
}

/// A broken pipe takes nothing from what the peer sent before it dropped:
/// that is still read, and the end after it.
async fn a_broken_pipe_keeps_what_was_received(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    server.write_all(b"bye").await.unwrap();
    drop(server);
    settle().await;
    t.note("the first write", client.write_all(b"one").await);
    settle().await;
    t.note("the second write", client.write_all(b"two").await);
    let mut bye = [0; 3];
    let read = client.read_exact(&mut bye).await;
    t.note("read", read.map(|_| Bytes(bye)));
    let mut buf = [0; 16];
    t.note("read again", client.read(&mut buf).await);
}

/// A peer that drops with data unread resets the connection, and the next
/// read says so.
async fn dropping_unread_data_resets_the_peer(t: &mut Transcript) {
    let mut client = reset_stream().await;
    let mut buf = [0; 16];
    t.note("read", client.read(&mut buf).await);
}

/// A reset is reported once. After that a read finds the end of the
/// stream, and a write is a broken pipe.
async fn a_reset_is_reported_once(t: &mut Transcript) {
    let mut client = reset_stream().await;
    let mut buf = [0; 16];
    t.note("the first read", client.read(&mut buf).await);
    t.note("the second read", client.read(&mut buf).await);
    t.note("write", client.write_all(b"x").await);
}

/// A write reports the reset when it is the first to ask. The writes
/// after it are broken pipes, and a read finds the end of the stream.
async fn a_write_reports_the_reset_first(t: &mut Transcript) {
    let mut client = reset_stream().await;
    t.note("the first write", client.write_all(b"x").await);
    t.note("the second write", client.write_all(b"x").await);
    let mut buf = [0; 16];
    t.note("read", client.read(&mut buf).await);
}

/// Shutting down a connection that was reset is no error, and leaves the
/// reset for a read to report.
async fn shutdown_after_a_reset_is_no_error(t: &mut Transcript) {
    let mut client = reset_stream().await;
    t.note("shutdown", client.shutdown().await);
    let mut buf = [0; 16];
    t.note("read", client.read(&mut buf).await);
}

/// A reset takes nothing from what had arrived before it: that is read
/// first, and the reset after it.
async fn a_reset_keeps_what_was_received(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    server.write_all(b"reply").await.unwrap();
    client.write_all(b"unread").await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    let mut reply = [0; 5];
    let read = client.read_exact(&mut reply).await;
    t.note("read", read.map(|_| Bytes(reply)));
    let mut buf = [0; 16];
    t.note("read again", client.read(&mut buf).await);
}

/// An end that writes and at once drops unread data has sent its bytes
/// before the reset: they are read first, and the reset after them.
async fn a_write_just_before_a_reset_arrives_first(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    settle().await;
    server.write_all(b"reply").await.unwrap();
    drop(server);
    settle().await;
    let mut reply = [0; 5];
    let read = client.read_exact(&mut reply).await;
    t.note("read", read.map(|_| Bytes(reply)));
    let mut buf = [0; 16];
    t.note("read again", client.read(&mut buf).await);
}

/// An end that writes, shuts down and at once drops unread data has sent
/// the end of its stream too: its bytes are read to that end, and the
/// reset only breaks the pipe.
async fn what_was_sent_before_dropping_unread_data_arrives(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    settle().await;
    server.write_all(b"bye").await.unwrap();
    server.shutdown().await.unwrap();
    drop(server);
    settle().await;
    let mut all = Vec::new();
    let read = client.read_to_end(&mut all).await;
    t.note("read to the end", read.map(|_| Bytes(&all)));
    t.note("write", client.write_all(b"x").await);
}

/// A reset that arrives after the end of the stream is no error to a read:
/// what the peer sent is read to its end, and only a write fails.
async fn a_reset_after_the_end_only_breaks_the_pipe(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    server.write_all(b"bye").await.unwrap();
    server.shutdown().await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    let mut all = Vec::new();
    let read = client.read_to_end(&mut all).await;
    t.note("read to the end", read.map(|_| Bytes(&all)));
    t.note("write", client.write_all(b"x").await);
}

/// Unread data resets the connection even when the end that sent it has
/// shut down, and only waits for an answer.
async fn unread_data_resets_a_peer_that_shut_down(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"unread").await.unwrap();
    server.shutdown().await.unwrap();
    settle().await;
    drop(client);
    settle().await;
    let mut buf = [0; 16];
    t.note("read", server.read(&mut buf).await);
}

/// A read that is waiting when the connection is reset is woken, and
/// reports the reset.
async fn a_waiting_read_is_woken_by_a_reset(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"unread").await.unwrap();
    settle().await;
    let mut buf = [0; 16];
    let mut reading = task::spawn(server.read(&mut buf));
    t.note("a read with nothing sent", reading.poll());
    drop(client);
    settle().await;
    t.note("woken", reading.is_woken());
    t.note("the read", reading.poll());
}

/// A write that is waiting for the peer to read is woken when the peer
/// drops instead, and reports the reset.
async fn a_waiting_write_is_woken_by_a_reset(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    fill(&mut client).await;
    let mut writing = task::spawn(client.write(b"more"));
    t.note("a write to a full connection", writing.poll());
    drop(server);
    settle().await;
    t.note("woken", writing.is_woken());
    t.note("the write", writing.poll());
}

/// Both ends keep both addresses while one direction is closed.
async fn a_half_close_keeps_the_addresses(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    client.shutdown().await.unwrap();
    settle().await;
    t.note("the end that shut down, of itself", client.local_addr());
    t.note("the end that shut down, of its peer", client.peer_addr());
    t.note("the other end, of itself", server.local_addr());
    t.note("the other end, of its peer", server.peer_addr());
}

/// Once both ends shut down, the connection is over: each end keeps its
/// own address, and has no peer.
async fn both_ends_shut_down_leaves_no_peer_address(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.shutdown().await.unwrap();
    settle().await;
    server.shutdown().await.unwrap();
    settle().await;
    t.note("the first to shut down, of itself", client.local_addr());
    t.note("the first to shut down, of its peer", client.peer_addr());
    t.note("the second, of itself", server.local_addr());
    t.note("the second, of its peer", server.peer_addr());
}

/// A reset is the end of the connection: the end that was reset keeps its
/// own address, and has no peer.
async fn a_reset_leaves_no_peer_address(t: &mut Transcript) {
    let client = reset_stream().await;
    t.note("of itself", client.local_addr());
    t.note("of its peer", client.peer_addr());
}

cases!(
    shutdown_ends_the_stream_for_the_peer,
    all_that_was_written_arrives_before_a_shutdown,
    a_half_closed_stream_still_reads,
    a_write_after_shutdown_is_a_broken_pipe,
    shutdown_twice_is_no_error,
    writes_to_a_peer_that_shut_down_arrive,
    the_end_is_read_again_and_again,
    a_drop_loses_nothing_that_was_written,
    an_unread_end_is_no_unread_data,
    a_waiting_read_is_woken_by_the_peer_dropping,
    writes_to_a_peer_that_dropped_break_the_pipe,
    a_long_write_to_a_peer_that_dropped_breaks_off,
    a_broken_pipe_keeps_what_was_received,
    dropping_unread_data_resets_the_peer,
    a_reset_is_reported_once,
    a_write_reports_the_reset_first,
    shutdown_after_a_reset_is_no_error,
    a_reset_keeps_what_was_received,
    a_write_just_before_a_reset_arrives_first,
    what_was_sent_before_dropping_unread_data_arrives,
    a_reset_after_the_end_only_breaks_the_pipe,
    unread_data_resets_a_peer_that_shut_down,
    a_waiting_read_is_woken_by_a_reset,
    a_waiting_write_is_woken_by_a_reset,
    a_half_close_keeps_the_addresses,
    both_ends_shut_down_leaves_no_peer_address,
    a_reset_leaves_no_peer_address,
);
