use super::*;
use std::io;
use std::task::Poll;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, ReadBuf};
use tokio_test::task::{self, Spawn};

/// What a peek or a read came to: its bytes, or its error.
type Seen = io::Result<Bytes<Vec<u8>>>;

/// What a peek sees, with room for `room` bytes.
async fn peek(stream: &net::TcpStream, room: usize) -> Seen {
    let mut buf = vec![0; room];
    let n = stream.peek(&mut buf).await?;
    buf.truncate(n);
    Ok(Bytes(buf))
}

/// What a read takes, with room for `room` bytes.
async fn read(stream: &mut (impl AsyncRead + Unpin), room: usize) -> Seen {
    let mut buf = vec![0; room];
    let n = stream.read(&mut buf).await?;
    buf.truncate(n);
    Ok(Bytes(buf))
}

/// What one `poll_peek` by `task` puts into a buffer of `room` bytes.
fn poll_peek(task: &mut Spawn<()>, stream: &net::TcpStream, room: usize) -> Poll<Seen> {
    let mut bytes = vec![0; room];
    let mut buf = ReadBuf::new(&mut bytes);
    let polled = task.enter(|cx, _| stream.poll_peek(cx, &mut buf));
    polled.map_ok(|_| Bytes(buf.filled().to_vec()))
}

/// A peek shows what has arrived and leaves it there: the next peek, and
/// the read after it, get the same bytes.
async fn a_peek_leaves_the_bytes(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"hello").await.unwrap();
    let mut buf = [0; 16];
    let peeked = server.peek(&mut buf).await;
    t.note("peek", peeked.map(|n| Bytes(&buf[..n])));
    let mut buf = [0; 16];
    let peeked = server.peek(&mut buf).await;
    t.note("peek again", peeked.map(|n| Bytes(&buf[..n])));
    let mut buf = [0; 16];
    let read = server.read(&mut buf).await;
    t.note("read", read.map(|n| Bytes(&buf[..n])));
    t.note("peek once it is read", soon(server.peek(&mut buf)).await);
}

/// A buffer shorter than what has arrived gets the front of it, and gets
/// the front again the next time: a peek does not move on.
async fn a_short_peek_sees_the_front_each_time(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"hello").await.unwrap();
    t.note("room for two", peek(&client, 2).await);
    t.note("room for two again", peek(&client, 2).await);
    t.note("room for all", peek(&client, 16).await);
}

/// A peek starts where the last read stopped.
async fn a_peek_after_a_read_sees_the_rest(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"hello").await.unwrap();
    t.note("read two", read(&mut server, 2).await);
    t.note("peek", peek(&server, 16).await);
}

/// Bytes that were written apart are peeked together, once they have all
/// arrived.
async fn a_peek_sees_every_piece_that_has_arrived(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"ab").await.unwrap();
    settle().await;
    t.note("after one piece", peek(&server, 16).await);
    client.write_all(b"cd").await.unwrap();
    settle().await;
    t.note("after two", peek(&server, 16).await);
    let mut all = [0; 4];
    let read = server.read_exact(&mut all).await;
    t.note("read", read.map(|_| Bytes(all)));
}

/// Peeking before every read of a long stream loses no byte and repeats
/// none: each read takes just what the peek before it saw.
async fn peeks_between_reads_keep_a_long_stream_whole(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    // More than the buffers of the simulation hold: its writer has to wait.
    let sent: Vec<u8> = (0..200_000).map(|i| (i % 251) as u8).collect();
    let writing = async {
        client.write_all(&sent).await.unwrap();
        client.shutdown().await.unwrap();
    };
    let reading = async {
        let (mut all, mut same) = (Vec::new(), true);
        loop {
            let mut peeked = [0; 1000];
            let n = server.peek(&mut peeked).await.unwrap();
            if n == 0 {
                break (all, same);
            }
            let mut taken = vec![0; n];
            server.read_exact(&mut taken).await.unwrap();
            same &= taken == peeked[..n];
            all.extend(taken);
        }
    };
    let ((), (all, same)) = tokio::join!(writing, reading);
    t.note("each read took what was peeked", same);
    t.note("all that was read", Bytes(&all));
    t.note("is all that was sent", all == sent);
}

/// A peek makes no room: a writer that a full connection holds up is
/// held up still after a peek, and gets on once the bytes are read.
async fn a_peek_makes_no_room_for_a_writer(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (chunk, mut sent) = (vec![b'.'; 65536], 0);
    // How much a connection holds is the machine's: write until a write waits.
    while let Poll::Ready(wrote) = soon(client.write(&chunk)).await {
        sent += wrote.unwrap();
    }
    t.note("peek", peek(&server, 16).await);
    let held_up = soon(client.write_all(b"more")).await;
    t.note("a write after the peek", held_up);
    let mut all = vec![0; sent];
    let (taken, wrote) = tokio::join!(server.read_exact(&mut all), client.write_all(b"more"));
    taken.unwrap();
    t.note("a write once all is read", wrote);
}

/// A peek on an empty socket waits, and the bytes that arrive wake it.
async fn a_peek_waits_for_bytes(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let mut waiting = task::spawn(peek(&server, 16));
    t.note("with nothing sent", waiting.poll());
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken", waiting.is_woken());
    t.note("the peek", waiting.poll());
}

/// Every `peek` that waits on a stream has a wakeup of its own: the bytes
/// wake two of them, and a `poll_peek` that waits beside them.
async fn every_peek_of_a_stream_is_woken(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let mut first = task::spawn(peek(&client, 16));
    let mut second = task::spawn(peek(&client, 16));
    let mut third = task::spawn(());
    t.note("a peek, with nothing sent", first.poll());
    t.note("a second peek", second.poll());
    let polled = poll_peek(&mut third, &client, 16);
    t.note("a poll_peek by a third task", polled);
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("the first is woken", first.is_woken());
    t.note("the second is woken", second.is_woken());
    t.note("the third is woken", third.is_woken());
    t.note("the first peek", first.poll());
    t.note("the second peek", second.poll());
}

/// A peek that was woken for bytes which a read then took goes back to
/// waiting, and the next bytes wake it again.
async fn a_peek_waits_again_when_its_bytes_are_gone(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let mut waiting = task::spawn(peek(&server, 16));
    t.note("with nothing sent", waiting.poll());
    client.write_all(b"one").await.unwrap();
    settle().await;
    t.note("woken", waiting.is_woken());
    let mut buf = [0; 16];
    let read = server.try_read(&mut buf);
    t.note("a read gets there first", read.map(|n| Bytes(&buf[..n])));
    t.note("the peek, with them gone", waiting.poll());
    client.write_all(b"two").await.unwrap();
    settle().await;
    t.note("woken again", waiting.is_woken());
    t.note("the peek", waiting.poll());
}

/// A peek with no room still waits for bytes to arrive, and then says
/// that it peeked none.
async fn a_peek_with_no_room_waits_all_the_same(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    t.note("with nothing sent", soon(peek(&server, 0)).await);
    client.write_all(b"hello").await.unwrap();
    t.note("once bytes have arrived", peek(&server, 0).await);
    t.note("with room", peek(&server, 16).await);
}

/// Tokio makes a task yield that peeks on and on without ever having to
/// wait: one poll does not get through a thousand peeks.
async fn a_task_that_peeks_on_and_on_has_to_yield(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    client.write_all(b"hello").await.unwrap();
    settle().await;
    let mut peeks = task::spawn(async {
        for _ in 0..1000 {
            peek(&server, 16).await?;
        }
        io::Result::Ok(())
    });
    let once = peeks.poll();
    t.note("a thousand peeks, polled once", &once);
    let peeked = match once {
        Poll::Ready(peeked) => peeked,
        Poll::Pending => peeks.await,
    };
    t.note("the peeks, in the end", peeked);
}

/// What the peer wrote before it closed is peeked first. Once that is read,
/// every `peek`, `poll_peek` and read comes back with no bytes.
async fn a_peek_sees_the_end_after_the_last_bytes(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"bye").await.unwrap();
    drop(client);
    settle().await;
    t.note("peek", peek(&server, 16).await);
    t.note("peek again", peek(&server, 16).await);
    t.note("read", read(&mut server, 16).await);
    t.note("peek at the end", peek(&server, 16).await);
    t.note("and again", peek(&server, 16).await);
    t.note("poll_peek", poll_peek(&mut task::spawn(()), &server, 16));
    t.note("read at the end", read(&mut server, 16).await);
    t.note("peek after that", peek(&server, 16).await);
}

/// A peek that waits when the peer closes is woken, with no bytes.
async fn a_waiting_peek_is_woken_by_the_end(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    let mut waiting = task::spawn(peek(&server, 16));
    t.note("while the peer is open", waiting.poll());
    drop(client);
    settle().await;
    t.note("woken", waiting.is_woken());
    t.note("the peek", waiting.poll());
}

/// A peek leaves bytes where they are, but not a reset, which is told once:
/// the first peek fails with it, and after that the stream is at its end.
async fn a_peek_uses_up_the_reset(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"unread").await.unwrap();
    settle().await;
    drop(client);
    settle().await;
    t.note("peek", peek(&server, 16).await);
    t.note("peek again", peek(&server, 16).await);
    t.note("poll_peek", poll_peek(&mut task::spawn(()), &server, 16));
    t.note("read", read(&mut server, 16).await);
}

/// A reset does not take away what arrived before it: those bytes are
/// peeked and read first, and the reset is told after them.
async fn a_peek_sees_what_arrived_before_a_reset(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"abc").await.unwrap();
    server.write_all(b"unread").await.unwrap();
    settle().await;
    drop(client);
    settle().await;
    t.note("peek", peek(&server, 16).await);
    t.note("read", read(&mut server, 16).await);
    t.note("peek once it is read", peek(&server, 16).await);
}

/// A peek that waits when the connection is reset is woken, with the
/// error.
async fn a_waiting_peek_is_woken_by_a_reset(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"unread").await.unwrap();
    settle().await;
    let mut waiting = task::spawn(peek(&server, 16));
    t.note("before the reset", waiting.poll());
    drop(client);
    settle().await;
    t.note("woken", waiting.is_woken());
    t.note("the peek", waiting.poll());
}

/// A write to a peer that has closed draws a reset, which takes nothing from
/// a peek: what the peer sent is still there, and the end after it.
async fn a_reset_drawn_by_a_write_takes_nothing_from_a_peek(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"bye").await.unwrap();
    drop(client);
    settle().await;
    t.note("the write that draws it", server.write_all(b"late").await);
    settle().await;
    t.note("a write after it", server.write_all(b"late").await);
    t.note("peek", peek(&server, 16).await);
    t.note("read", read(&mut server, 16).await);
    t.note("peek once it is read", peek(&server, 16).await);
}

/// A peer that shuts down and then closes on unread bytes sends the end of
/// its stream, and a reset behind it: a peek sees the end, and no error.
async fn the_end_sent_ahead_of_a_reset_is_what_a_peek_sees(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    server.write_all(b"unread").await.unwrap();
    settle().await;
    client.shutdown().await.unwrap();
    drop(client);
    settle().await;
    t.note("peek", peek(&server, 16).await);
    t.note("peek again", peek(&server, 16).await);
    t.note("a write after the reset", server.write_all(b"late").await);
}

/// `poll_peek` is ready at once with what has arrived, and leaves it
/// there.
async fn poll_peek_leaves_the_bytes(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"hello").await.unwrap();
    settle().await;
    let mut task = task::spawn(());
    t.note("poll_peek", poll_peek(&mut task, &server, 16));
    t.note("poll_peek again", poll_peek(&mut task, &server, 16));
    t.note("read", read(&mut server, 16).await);
    t.note("poll_peek after it", poll_peek(&mut task, &server, 16));
}

/// `poll_peek` on an empty socket is pending, and the bytes that arrive
/// wake the task that called it.
async fn poll_peek_waits_for_bytes(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let mut task = task::spawn(());
    t.note("with nothing sent", poll_peek(&mut task, &client, 16));
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken", task.is_woken());
    t.note("poll_peek", poll_peek(&mut task, &client, 16));
}

/// A reset wakes the task that polled a peek, and its next `poll_peek` is
/// ready with the error.
async fn poll_peek_is_woken_by_a_reset(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"unread").await.unwrap();
    settle().await;
    let mut task = task::spawn(());
    t.note("before the reset", poll_peek(&mut task, &server, 16));
    drop(client);
    settle().await;
    t.note("woken", task.is_woken());
    t.note("poll_peek", poll_peek(&mut task, &server, 16));
}

/// `poll_peek` puts what it peeks after what the buffer holds already, as
/// far as there is room, and counts what it added.
async fn poll_peek_adds_to_what_the_buffer_holds(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    client.write_all(b"hello").await.unwrap();
    settle().await;
    let mut task = task::spawn(());
    let mut bytes = [0; 12];
    let mut buf = ReadBuf::new(&mut bytes);
    buf.put_slice(b"kept:");
    for room in ["with room for all", "with room for two", "with no room"] {
        t.note(room, task.enter(|cx, _| server.poll_peek(cx, &mut buf)));
        t.note("the buffer", Bytes(buf.filled()));
    }
}

/// `poll_peek` and a read share one wakeup, for the task that waited last:
/// after two tasks poll a peek and a third reads, bytes wake the third alone.
async fn only_the_last_to_poll_a_peek_or_a_read_is_woken(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut first, mut second) = (task::spawn(()), task::spawn(()));
    t.note("a task polls a peek", poll_peek(&mut first, &server, 16));
    t.note("a second task does", poll_peek(&mut second, &server, 16));
    let mut third = task::spawn(read(&mut server, 16));
    t.note("a third task reads", third.poll());
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("the first is woken", first.is_woken());
    t.note("the second is woken", second.is_woken());
    t.note("the third is woken", third.is_woken());
    t.note("the read", third.poll());
}

/// Tokio charges `poll_peek` to the budget of its task: a task that polls on
/// and on is told to wait, and woken to go on, though the bytes are there.
async fn a_task_that_polls_a_peek_on_and_on_is_told_to_wait(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    client.write_all(b"hello").await.unwrap();
    settle().await;
    let mut task = task::spawn(());
    t.note("poll_peek", poll_peek(&mut task, &server, 16));
    let told = (0..1000).any(|_| poll_peek(&mut task, &server, 16).is_pending());
    t.note("told to wait, in a thousand more", told);
    settle().await;
    t.note("woken", task.is_woken());
    t.note("poll_peek, then", poll_peek(&mut task, &server, 16));
}

/// A borrowed read half peeks what its stream holds, by `peek` and by
/// `poll_peek`, and leaves it to be read.
async fn a_borrowed_read_half_peeks(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut half, _) = server.split();
    client.write_all(b"hello").await.unwrap();
    let mut bytes = [0; 16];
    let peeked = half.peek(&mut bytes).await;
    t.note("peek", peeked.map(|n| Bytes(&bytes[..n])));
    let mut bytes = [0; 16];
    let mut buf = ReadBuf::new(&mut bytes);
    let polled = task::spawn(()).enter(|cx, _| half.poll_peek(cx, &mut buf));
    t.note("poll_peek", polled.map_ok(|_| Bytes(buf.filled())));
    t.note("read", read(&mut half, 16).await);
}

/// Dropping the owned write half closes that direction alone: the read half
/// still peeks what the peer sends, by `peek` and by `poll_peek`.
async fn an_owned_read_half_peeks_once_its_write_half_is_dropped(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let (mut half, write_half) = server.into_split();
    drop(write_half);
    settle().await;
    t.note("the peer reads the end", read(&mut client, 16).await);
    client.write_all(b"hello").await.unwrap();
    let mut bytes = [0; 16];
    let peeked = half.peek(&mut bytes).await;
    t.note("peek", peeked.map(|n| Bytes(&bytes[..n])));
    let mut bytes = [0; 16];
    let mut buf = ReadBuf::new(&mut bytes);
    let polled = task::spawn(()).enter(|cx, _| half.poll_peek(cx, &mut buf));
    t.note("poll_peek", polled.map_ok(|_| Bytes(buf.filled())));
    t.note("read", read(&mut half, 16).await);
}

/// The `peek` of a read half waits on an empty socket, and the bytes that
/// arrive wake it.
async fn the_peek_of_a_read_half_waits_for_bytes(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut half, _) = server.split();
    let mut bytes = [0; 16];
    let mut waiting = task::spawn(half.peek(&mut bytes));
    t.note("with nothing sent", waiting.poll());
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken", waiting.is_woken());
    let peeked = waiting.poll();
    drop(waiting);
    t.note("the peek", peeked.map_ok(|n| Bytes(&bytes[..n])));
}

/// The `peek` of a read half is a `poll_peek` underneath: when another task
/// calls `poll_peek` on the stream after it, the bytes wake that task alone.
async fn a_poll_peek_takes_the_wakeup_of_a_half_that_peeks(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let (mut half, write_half) = server.into_split();
    let mut bytes = [0; 16];
    let mut waiting = task::spawn(half.peek(&mut bytes));
    t.note("the half peeks", waiting.poll());
    let mut other = task::spawn(());
    let polled = poll_peek(&mut other, write_half.as_ref(), 16);
    t.note("another task polls the stream", polled);
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("the half is woken", waiting.is_woken());
    t.note("the other task is woken", other.is_woken());
}

cases!(
    a_peek_leaves_the_bytes,
    a_short_peek_sees_the_front_each_time,
    a_peek_after_a_read_sees_the_rest,
    a_peek_sees_every_piece_that_has_arrived,
    peeks_between_reads_keep_a_long_stream_whole,
    a_peek_makes_no_room_for_a_writer,
    a_peek_waits_for_bytes,
    every_peek_of_a_stream_is_woken,
    a_peek_waits_again_when_its_bytes_are_gone,
    a_peek_with_no_room_waits_all_the_same,
    a_task_that_peeks_on_and_on_has_to_yield,
    a_peek_sees_the_end_after_the_last_bytes,
    a_waiting_peek_is_woken_by_the_end,
    a_peek_uses_up_the_reset,
    a_peek_sees_what_arrived_before_a_reset,
    a_waiting_peek_is_woken_by_a_reset,
    a_reset_drawn_by_a_write_takes_nothing_from_a_peek,
    the_end_sent_ahead_of_a_reset_is_what_a_peek_sees,
    poll_peek_leaves_the_bytes,
    poll_peek_waits_for_bytes,
    poll_peek_is_woken_by_a_reset,
    poll_peek_adds_to_what_the_buffer_holds,
    only_the_last_to_poll_a_peek_or_a_read_is_woken,
    a_task_that_polls_a_peek_on_and_on_is_told_to_wait,
    a_borrowed_read_half_peeks,
    an_owned_read_half_peeks_once_its_write_half_is_dropped,
    the_peek_of_a_read_half_waits_for_bytes,
    a_poll_peek_takes_the_wakeup_of_a_half_that_peeks,
);
