use super::*;
use std::io::{self, IoSlice};
use std::ops::Range;
use std::pin::pin;
use std::task::Poll;
use tokio::io::{copy, copy_bidirectional, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::join;
use tokio_test::task;

/// What [`fill`] gives a write at a time.
const CHUNK: usize = 1 << 20;

/// The bytes at `range` of a stream that does not repeat, so that a
/// stream with a part of it lost, doubled or out of place does not pass
/// for the one written.
fn pattern(range: Range<usize>) -> Vec<u8> {
    let byte = |at: usize| (at as u32).wrapping_mul(0x9e37_79b1).to_be_bytes()[0];
    range.map(byte).collect()
}

/// Fills a connection that nobody reads: writes [`pattern`] until a write
/// has to wait. Returns how much the connection took, which is up to the
/// system.
async fn fill(stream: &mut net::TcpStream) -> usize {
    let mut held = 0;
    while let Poll::Ready(wrote) = soon(stream.write(&pattern(held..held + CHUNK))).await {
        held += wrote.unwrap();
    }
    held
}

/// A read takes no more than its buffer holds, and leaves the rest for
/// the reads after it.
async fn a_read_takes_no_more_than_its_buffer(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"hello world").await.unwrap();
    settle().await;
    let mut buf = [0; 4];
    for label in ["the first read", "the second", "the third"] {
        let read = server.read(&mut buf).await;
        t.note(label, read.map(|n| Bytes(&buf[..n])));
    }
    t.note("a fourth", soon(server.read(&mut buf)).await);
}

/// A read with nothing to read waits, and bytes that arrive wake it.
async fn a_read_waits_for_bytes(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let mut buf = [0; 16];
    let mut read = task::spawn(server.read(&mut buf));
    t.note("a read of an idle connection", read.poll());
    settle().await;
    t.note("woken with nothing sent", read.is_woken());
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken once the peer wrote", read.is_woken());
    let polled = read.poll();
    drop(read);
    t.note("the read", polled.map_ok(|n| Bytes(&buf[..n])));
}

/// A read into an empty buffer waits for bytes as any read does, and
/// takes none of them.
async fn an_empty_read_waits_and_takes_nothing(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    t.note("with nothing to read", soon(server.read(&mut [])).await);
    client.write_all(b"hello").await.unwrap();
    t.note("with bytes to read", server.read(&mut []).await);
    let mut buf = [0; 16];
    let read = server.read(&mut buf).await;
    t.note("a read with room", read.map(|n| Bytes(&buf[..n])));
    client.shutdown().await.unwrap();
    t.note("at the end of the stream", server.read(&mut []).await);
}

/// `read_exact` goes on waiting until its buffer is full: bytes that do
/// not fill it wake it, and it waits again.
async fn read_exact_waits_for_all_of_it(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let mut buf = [0; 10];
    let mut read = task::spawn(server.read_exact(&mut buf));
    t.note("with nothing there", read.poll());
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("woken by half of it", read.is_woken());
    t.note("with half of it there", read.poll());
    client.write_all(b"world").await.unwrap();
    settle().await;
    t.note("woken by the other half", read.is_woken());
    let polled = read.poll();
    drop(read);
    t.note("with all of it there", polled.map_ok(|n| Bytes(&buf[..n])));
}

/// `read_exact` fails when the stream ends before its buffer is full.
async fn read_exact_fails_at_an_early_end(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"hel").await.unwrap();
    client.shutdown().await.unwrap();
    let mut buf = [0; 5];
    t.note("read_exact", server.read_exact(&mut buf).await);
    t.note("a read after it", server.read(&mut buf).await);
}

/// `read_to_end` waits for the end of the stream, however much has
/// arrived.
async fn read_to_end_waits_for_the_end(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let mut all = Vec::new();
    let mut read = task::spawn(server.read_to_end(&mut all));
    client.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("with bytes there and more to come", read.poll());
    client.write_all(b" world").await.unwrap();
    client.shutdown().await.unwrap();
    settle().await;
    t.note("woken once the peer is done", read.is_woken());
    let polled = read.poll();
    drop(read);
    t.note("read_to_end", polled);
    t.note("what it read", Bytes(&all));
}

/// `read_buf` appends what it reads to what its buffer holds.
async fn read_buf_appends_to_its_buffer(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"world").await.unwrap();
    client.shutdown().await.unwrap();
    settle().await;
    let mut buf = b"hello ".to_vec();
    t.note("read_buf", server.read_buf(&mut buf).await);
    t.note("at the end of the stream", server.read_buf(&mut buf).await);
    t.note("the buffer", Bytes(&buf));
}

/// A write says how much of its buffer it took: the peer reads as much as
/// the writes said, and no more.
async fn a_write_says_how_much_it_took(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    t.note("a write of five bytes", client.write(b"hello").await);
    let held = fill(&mut client).await;
    let taken = [b"hello".to_vec(), pattern(0..held)].concat();
    let mut got = vec![0; taken.len()];
    let read = server.read_exact(&mut got).await;
    t.note(
        "the peer reads what the writes took",
        read.map(|_| got == taken),
    );
    t.note("a read after that", soon(server.read(&mut got)).await);
}

/// An empty write sends nothing: the peer has nothing to read.
async fn an_empty_write_sends_nothing(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    t.note("write", client.write(b"").await);
    t.note("write_all", client.write_all(b"").await);
    let mut buf = [0; 16];
    t.note("the peer reads", soon(server.read(&mut buf)).await);
}

/// Tokio waits for a connection to take bytes before it writes, even no
/// bytes: an empty write to a full connection waits for the peer to read.
async fn an_empty_write_waits_on_a_full_connection(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let mut held = vec![0; fill(&mut client).await];
    t.note("with nobody reading", soon(client.write(b"")).await);
    server.read_exact(&mut held).await.unwrap();
    t.note("once the peer has read", client.write(b"").await);
}

/// Bytes arrive in the order they were written.
async fn bytes_arrive_in_the_order_written(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    for word in ["one ", "two ", "three ", "four"] {
        client.write_all(word.as_bytes()).await.unwrap();
    }
    client.shutdown().await.unwrap();
    let mut all = Vec::new();
    t.note("read_to_end", server.read_to_end(&mut all).await);
    t.note("what arrived", Bytes(&all));
}

/// A stream does not keep where one write ended and the next began.
async fn writes_leave_no_boundaries(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    for part in ["ab", "cde", "f"] {
        client.write_all(part.as_bytes()).await.unwrap();
    }
    let mut buf = [0; 4];
    let read = server.read_exact(&mut buf).await;
    t.note("four bytes", read.map(|n| Bytes(&buf[..n])));
    let read = server.read_exact(&mut buf[..2]).await;
    t.note("two more", read.map(|n| Bytes(&buf[..n])));
}

/// Many small writes arrive as the one stream they add up to.
async fn many_writes_make_one_stream(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let data = pattern(0..100_000);
    let send = async {
        for chunk in data.chunks(777) {
            client.write_all(chunk).await?;
        }
        client.shutdown().await
    };
    let mut all = Vec::new();
    let (sent, read) = join!(send, server.read_to_end(&mut all));
    t.note("the writes", sent);
    t.note("read_to_end", read);
    t.note("what arrived", Bytes(&all));
}

/// A flush has nothing to wait for: what was written is on its way
/// already, and a full connection does not hold a flush up.
async fn flush_has_nothing_to_wait_for(t: &mut Transcript) {
    let (mut client, _server) = tcp_pair().await;
    t.note("with nothing written", client.flush().await);
    client.write_all(b"hello").await.unwrap();
    t.note("after a write", client.flush().await);
    fill(&mut client).await;
    t.note("on a full connection", soon(client.flush()).await);
}

/// A stream and its write halves say that they write vectored.
async fn a_stream_says_it_writes_vectored(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    t.note("the stream", client.is_write_vectored());
    let (_, write) = client.split();
    t.note("its borrowed write half", write.is_write_vectored());
    let (_read, write) = server.into_split();
    t.note("an owned write half", write.is_write_vectored());
}

/// A vectored write takes all of its slices at once.
async fn a_vectored_write_takes_every_slice(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let parts = ["one ", "two ", "three"].map(|part| IoSlice::new(part.as_bytes()));
    t.note("write_vectored", client.write_vectored(&parts).await);
    client.shutdown().await.unwrap();
    let mut all = Vec::new();
    let read = server.read_to_end(&mut all).await;
    t.note("what the peer reads", read.map(|_| Bytes(&all)));
}

/// A write to a full connection waits for the peer to read: nothing wakes
/// it while nobody does, and it goes through once the peer has.
async fn a_writer_waits_for_the_reader(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let held = fill(&mut client).await;
    let mut write = task::spawn(client.write_all(b"more"));
    t.note("a write to a full connection", write.poll());
    settle().await;
    t.note("woken with nobody reading", write.is_woken());
    let mut got = vec![0; held];
    let read = server.read_exact(&mut got).await;
    let whole = read.map(|_| got == pattern(0..held));
    t.note("the peer reads what the connection held", whole);
    settle().await;
    t.note("woken once the peer has read", write.is_woken());
    t.note("the write, polled again", write.poll());
    let mut more = [0; 4];
    let read = server.read_exact(&mut more).await;
    t.note("what the peer reads then", read.map(|_| Bytes(more)));
}

/// A byte read from a full connection makes no room to write: Linux tells
/// a writer of room only when there is a good deal of it.
async fn a_byte_read_makes_no_room_to_write(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    fill(&mut client).await;
    t.note(
        "the peer reads a byte",
        server.read_exact(&mut [0; 1]).await,
    );
    t.note("a write of a byte", soon(client.write_all(b"x")).await);
}

/// Linux takes megabytes into the buffers of a connection over the
/// loopback: a write of 160 KiB is done before anyone reads.
async fn the_buffers_take_a_write_nobody_reads(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let data = pattern(0..160 << 10);
    let mut write = pin!(client.write_all(&data));
    let unread = soon(write.as_mut()).await;
    t.note("write 160 KiB, with nobody reading", &unread);
    let mut got = vec![0; data.len()];
    let read = match unread {
        Poll::Ready(_) => server.read_exact(&mut got).await,
        Poll::Pending => join!(write, server.read_exact(&mut got)).1,
    };
    t.note("what the peer reads", read.map(|_| Bytes(&got)));
}

/// A writer that waits on a full connection fails when the peer goes
/// away without having read: that resets the connection.
async fn a_waiting_writer_fails_when_the_reader_goes(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    fill(&mut client).await;
    let mut write = task::spawn(client.write_all(b"more"));
    t.note("a write to a full connection", write.poll());
    drop(server);
    t.note("the write, once the peer is gone", write.await);
}

/// Tokio makes a task yield that goes on with its I/O without ever having
/// to wait: one poll does not get through a thousand writes.
async fn a_task_that_never_waits_has_to_yield(t: &mut Transcript) {
    let (mut client, _server) = tcp_pair().await;
    let mut writes = task::spawn(async {
        for _ in 0..1000 {
            client.write_all(b"x").await?;
        }
        io::Result::Ok(())
    });
    let once = writes.poll();
    t.note("a thousand writes of a byte, polled once", &once);
    let wrote = match once {
        Poll::Ready(wrote) => wrote,
        Poll::Pending => writes.await,
    };
    t.note("the writes, in the end", wrote);
}

/// Megabytes cross in both directions at once, and each lot arrives
/// whole.
async fn megabytes_cross_both_ways_at_once(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (there, mut back) = (pattern(0..4 << 20), pattern(0..3 << 20));
    back.reverse();
    let (mut got_there, mut got_back) = (vec![0; there.len()], vec![0; back.len()]);
    let (mut client_read, mut client_write) = client.split();
    let (mut server_read, mut server_write) = server.split();
    let (sent_there, sent_back, read_there, read_back) = join!(
        client_write.write_all(&there),
        server_write.write_all(&back),
        server_read.read_exact(&mut got_there),
        client_read.read_exact(&mut got_back),
    );
    t.note("the client writes 4 MiB", sent_there);
    t.note("the server writes 3 MiB", sent_back);
    t.note("the server reads", read_there.map(|_| Bytes(&got_there)));
    t.note("the client reads", read_back.map(|_| Bytes(&got_back)));
}

/// `copy` carries a stream into another until the first one ends, says
/// how much that was, and leaves the other one open.
async fn copy_carries_a_stream_to_its_end(t: &mut Transcript) {
    let (mut source, mut inward) = tcp_pair().await;
    let (mut outward, mut sink) = tcp_pair().await;
    let data = pattern(0..1 << 20);
    let send = async {
        source.write_all(&data).await?;
        source.shutdown().await
    };
    let mut got = vec![0; data.len()];
    let carried = copy(&mut inward, &mut outward);
    let (sent, copied, read) = join!(send, carried, sink.read_exact(&mut got));
    t.note("the source writes 1 MiB and ends", sent);
    t.note("copy", copied);
    t.note("what the far end read", read.map(|_| Bytes(&got)));
    t.note("a read there after that", soon(sink.read(&mut got)).await);
}

/// `copy` from the read half of a stream into its write half is an echo.
async fn copy_echoes_a_stream_back(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut read, mut write) = server.split();
    let talk = async {
        let mut echo = [0; 10];
        client.write_all(b"hello").await?;
        client.read_exact(&mut echo[..5]).await?;
        client.write_all(b"world").await?;
        client.read_exact(&mut echo[5..]).await?;
        client.shutdown().await.map(|()| echo)
    };
    let (copied, echo) = join!(copy(&mut read, &mut write), talk);
    t.note("what came back", echo.map(Bytes));
    t.note("copy, once the client ended", copied);
}

/// `copy_bidirectional` carries two streams into each other, and passes
/// the end of each on to the other.
async fn copy_bidirectional_joins_two_connections(t: &mut Transcript) {
    let (mut client, mut near) = tcp_pair().await;
    let (mut far, mut server) = tcp_pair().await;
    let talk = async {
        let (mut asked, mut answered) = (Vec::new(), Vec::new());
        client.write_all(b"ping").await?;
        client.shutdown().await?;
        server.read_to_end(&mut asked).await?;
        server.write_all(b"pong!").await?;
        server.shutdown().await?;
        client.read_to_end(&mut answered).await?;
        io::Result::Ok((Bytes(asked), Bytes(answered)))
    };
    let (copied, talked) = join!(copy_bidirectional(&mut near, &mut far), talk);
    t.note("what the server and the client read", talked);
    t.note("copied each way", copied);
}

cases!(
    a_read_takes_no_more_than_its_buffer,
    a_read_waits_for_bytes,
    an_empty_read_waits_and_takes_nothing,
    read_exact_waits_for_all_of_it,
    read_exact_fails_at_an_early_end,
    read_to_end_waits_for_the_end,
    read_buf_appends_to_its_buffer,
    a_write_says_how_much_it_took,
    an_empty_write_sends_nothing,
    an_empty_write_waits_on_a_full_connection,
    bytes_arrive_in_the_order_written,
    writes_leave_no_boundaries,
    many_writes_make_one_stream,
    flush_has_nothing_to_wait_for,
    a_stream_says_it_writes_vectored,
    a_vectored_write_takes_every_slice,
    a_writer_waits_for_the_reader,
    a_byte_read_makes_no_room_to_write,
    the_buffers_take_a_write_nobody_reads,
    a_waiting_writer_fails_when_the_reader_goes,
    a_task_that_never_waits_has_to_yield,
    megabytes_cross_both_ways_at_once,
    copy_carries_a_stream_to_its_end,
    copy_echoes_a_stream_back,
    copy_bidirectional_joins_two_connections,
);
