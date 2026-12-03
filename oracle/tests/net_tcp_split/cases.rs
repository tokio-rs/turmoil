use super::net::tcp::{OwnedWriteHalf, ReuniteError};
use super::*;
use std::future::poll_fn;
use std::io::{ErrorKind, IoSlice, IoSliceMut};
use std::ptr;
use tokio::io::{self, AsyncReadExt, AsyncWrite, AsyncWriteExt, Interest, ReadBuf};
use tokio_test::task;

/// A megabyte, in a pattern that no size of buffer divides.
fn megabyte() -> Vec<u8> {
    (0..=250).cycle().take(1 << 20).collect()
}

/// What a reunion came to, without the stream or the halves it holds.
fn reunion(reunited: &Result<net::TcpStream, ReuniteError>) -> Result<(), String> {
    reunited.as_ref().map(|_| ()).map_err(ToString::to_string)
}

/// Writes through `wr` until the stream takes no more for a while, and
/// returns what it took.
async fn fill(wr: &OwnedWriteHalf) -> Vec<u8> {
    let chunk = megabyte();
    let mut taken = Vec::new();
    while soon(wr.writable()).await.is_ready() {
        match wr.try_write(&chunk) {
            Ok(n) => taken.extend_from_slice(&chunk[..n]),
            Err(full) => assert_eq!(full.kind(), ErrorKind::WouldBlock),
        }
    }
    taken
}

/// A stream that its peer has reset, by dropping it with bytes unread.
async fn reset_stream() -> net::TcpStream {
    let (mut client, server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    client
}

/// The write half writes to the peer and the read half reads from it. Both
/// borrow the stream, which is whole again when they are gone: nothing was
/// shut down.
async fn bytes_cross_through_borrowed_halves(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut rd, mut wr) = client.split();
    let mut buf = [0; 16];
    t.note("write through the write half", wr.write_all(b"ping").await);
    t.note("flush", wr.flush().await);
    let read = server.read(&mut buf).await;
    t.note("the peer reads", read.map(|n| Bytes(&buf[..n])));
    t.note("the peer writes", server.write_all(b"pong").await);
    let read = rd.read(&mut buf).await;
    t.note("read through the read half", read.map(|n| Bytes(&buf[..n])));
    let read = soon(server.read(&mut buf)).await;
    t.note("the peer reads, with the halves gone", read);
    t.note("write through the stream", client.write_all(b"whole").await);
    let read = server.read(&mut buf).await;
    t.note("the peer reads that", read.map(|n| Bytes(&buf[..n])));
}

/// The two halves work at once: a megabyte goes out through the write half
/// while the peer sends it back and the read half reads it.
async fn borrowed_halves_work_at_once(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut rd, mut wr) = client.split();
    let (mut from, mut to) = server.split();
    let (sent, mut back) = (megabyte(), Vec::new());
    let write = async { (wr.write_all(&sent).await, wr.shutdown().await) };
    let echo = async { (io::copy(&mut from, &mut to).await, to.shutdown().await) };
    let (wrote, echoed, read) = tokio::join!(write, echo, rd.read_to_end(&mut back));
    t.note("write, and shut down", wrote);
    t.note("the peer sends it back, and shuts down", echoed);
    t.note("read to the end", read);
    t.note("what came back is what was sent", back == sent);
}

/// The owned halves part ways: one task writes a megabyte and drops its
/// half, while another reads to the end what the peer sends back.
async fn owned_halves_work_in_two_tasks(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    let (mut rd, mut wr) = client.into_split();
    let (mut from, mut to) = server.into_split();
    let writer = tokio::spawn(async move { wr.write_all(&megabyte()).await });
    let echo = tokio::spawn(async move { io::copy(&mut from, &mut to).await });
    let reader = tokio::spawn(async move {
        let mut back = Vec::new();
        let read = rd.read_to_end(&mut back).await;
        (read, back)
    });
    t.note("the task that writes", writer.await.unwrap());
    t.note("the task of the peer", echo.await.unwrap());
    let (read, back) = reader.await.unwrap();
    t.note("the task that reads", read);
    t.note("what came back is what was sent", back == megabyte());
}

/// A read that waits on the read half does not hold up the write half, and
/// is woken when the peer answers.
async fn a_read_that_waits_leaves_the_write_half_free(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut rd, mut wr) = client.split();
    let (mut asked, mut answer) = ([0; 4], [0; 4]);
    let mut reading = task::spawn(rd.read_exact(&mut answer));
    t.note("a read with nothing sent", reading.poll());
    t.note("a write meanwhile", wr.write_all(b"ping").await);
    let read = server.read_exact(&mut asked).await;
    t.note("the peer reads", read.map(|_| Bytes(asked)));
    t.note("the peer answers", server.write_all(b"pong").await);
    settle().await;
    t.note("the read is woken", reading.is_woken());
    t.note("the read", reading.poll());
    drop(reading);
    t.note("what it read", Bytes(answer));
}

/// Dropping the owned write half shuts the stream down for writing: the
/// peer reads what was written and then the end, while the read half goes
/// on reading what the peer writes.
async fn dropping_the_owned_write_half_ends_writing(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (mut rd, mut wr) = client.into_split();
    t.note("write", wr.write_all(b"last words").await);
    drop(wr);
    let mut heard = Vec::new();
    let read = server.read_to_end(&mut heard).await;
    t.note("the peer reads to the end", read.map(|_| Bytes(&heard)));
    let mut buf = [0; 16];
    let read = soon(rd.read(&mut buf)).await;
    t.note("the read half, with nothing sent", read);
    t.note("the peer writes", server.write_all(b"reply").await);
    let read = rd.read(&mut buf).await;
    t.note("the read half reads", read.map(|n| Bytes(&buf[..n])));
    drop(server);
    t.note("the read half, with the peer gone", rd.read(&mut buf).await);
}

/// Dropping the write half of a stream that is full loses nothing: the
/// peer reads all that the stream took, and then the end.
async fn dropping_the_write_half_of_a_full_stream_loses_nothing(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (_rd, wr) = client.into_split();
    let taken = fill(&wr).await;
    drop(wr);
    let mut heard = Vec::new();
    let read = server.read_to_end(&mut heard).await;
    t.note("the peer reads to the end", read.map(|_| ()));
    t.note("what it read is what the stream took", heard == taken);
}

/// Dropping the owned read half shuts nothing down: the write half writes
/// on, and the peer can write too, to nobody.
async fn dropping_the_owned_read_half_ends_nothing(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (rd, mut wr) = client.into_split();
    drop(rd);
    let mut buf = [0; 16];
    let read = soon(server.read(&mut buf)).await;
    t.note("the peer reads, with nothing sent", read);
    t.note("the peer writes", server.write_all(b"anyone?").await);
    t.note("the write half writes", wr.write_all(b"only me").await);
    let read = server.read(&mut buf).await;
    t.note("the peer reads", read.map(|n| Bytes(&buf[..n])));
}

/// Both owned halves dropped while bytes from the peer are unread. The
/// write half shuts the stream down before the stream is closed, so the
/// peer reads what was written and then the end, where a stream that is
/// dropped whole would have reset it. The close still sends its reset, but
/// after the end: all the peer finds of it is a broken pipe to write to.
async fn dropping_both_owned_halves_with_bytes_unread(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (rd, mut wr) = client.into_split();
    server.write_all(b"unread").await.unwrap();
    settle().await;
    t.note("write", wr.write_all(b"goodbye").await);
    drop((rd, wr));
    settle().await;
    let mut heard = Vec::new();
    let read = server.read_to_end(&mut heard).await;
    t.note("the peer reads to the end", read.map(|_| Bytes(&heard)));
    t.note("the peer writes", server.write_all(b"more").await);
}

/// A write half that is forgotten goes without a shutdown: the stream is
/// open for writing until the read half is dropped.
async fn a_forgotten_write_half_shuts_nothing_down(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (rd, wr) = client.into_split();
    wr.forget();
    let stream: &net::TcpStream = rd.as_ref();
    let mut buf = [0; 16];
    settle().await;
    let wrote = stream.try_write(b"late");
    t.note("a write through the stream of the read half", wrote);
    let read = server.read(&mut buf).await;
    t.note("the peer reads", read.map(|n| Bytes(&buf[..n])));
    t.note("the peer reads on", soon(server.read(&mut buf)).await);
    drop(rd);
    let read = server.read(&mut buf).await;
    t.note("the peer reads, with the read half gone", read);
}

/// Forgetting the write half when the read half is gone already closes the
/// stream.
async fn forgetting_the_last_half_closes_the_stream(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (rd, wr) = client.into_split();
    drop(rd);
    let mut buf = [0; 16];
    let read = soon(server.read(&mut buf)).await;
    t.note("the peer reads, with the read half gone", read);
    wr.forget();
    let read = server.read(&mut buf).await;
    t.note("the peer reads, with the write half forgotten", read);
}

/// Halves of one stream reunite into it, whichever takes the other back,
/// and the stream was never shut down.
async fn halves_of_one_stream_reunite(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (rd, wr) = client.into_split();
    let reunited = rd.reunite(wr);
    t.note("the read half takes the other back", reunion(&reunited));
    let (rd, wr) = reunited.unwrap().into_split();
    let reunited = wr.reunite(rd);
    t.note("the write half takes the other back", reunion(&reunited));
    let mut client = reunited.unwrap();
    let mut buf = [0; 16];
    t.note("write through the stream", client.write_all(b"whole").await);
    let read = server.read(&mut buf).await;
    t.note("the peer reads", read.map(|n| Bytes(&buf[..n])));
    t.note("the peer reads on", soon(server.read(&mut buf)).await);
    t.note("the peer writes", server.write_all(b"indeed").await);
    let read = client.read(&mut buf).await;
    t.note("read through the stream", read.map(|n| Bytes(&buf[..n])));
}

/// Halves of two streams do not reunite, whichever asks. The error says so
/// and gives both halves back as they were: nothing was shut down.
async fn halves_of_two_streams_do_not_reunite(t: &mut Transcript) {
    let (one, mut peer_of_one) = tcp_pair().await;
    let (other, mut peer_of_other) = tcp_pair().await;
    let (rd, _wr_of_one) = one.into_split();
    let (_rd_of_other, wr) = other.into_split();
    let refused = rd.reunite(wr);
    t.note("reunite, by the read half", reunion(&refused));
    let ReuniteError(rd, wr) = refused.unwrap_err();
    let refused = wr.reunite(rd);
    t.note("reunite, by the write half", reunion(&refused));
    let ReuniteError(mut rd, mut wr) = refused.unwrap_err();
    let mut buf = [0; 16];
    t.note("the write half then writes", wr.write_all(b"intact").await);
    let read = peer_of_other.read(&mut buf).await;
    t.note("and its peer reads", read.map(|n| Bytes(&buf[..n])));
    peer_of_one.write_all(b"so am I").await.unwrap();
    let read = rd.read(&mut buf).await;
    t.note("the read half then reads", read.map(|n| Bytes(&buf[..n])));
}

/// The halves tell the addresses of their stream.
async fn the_halves_tell_the_addresses_of_the_stream(t: &mut Transcript) {
    let (mut client, _server) = tcp_pair().await;
    t.note("the stream, of itself", client.local_addr());
    t.note("the stream, of its peer", client.peer_addr());
    let (rd, wr) = client.split();
    t.note("the borrowed read half, of itself", rd.local_addr());
    t.note("the borrowed read half, of its peer", rd.peer_addr());
    t.note("the borrowed write half, of itself", wr.local_addr());
    t.note("the borrowed write half, of its peer", wr.peer_addr());
    let (rd, wr) = client.into_split();
    t.note("the owned read half, of itself", rd.local_addr());
    t.note("the owned read half, of its peer", rd.peer_addr());
    t.note("the owned write half, of itself", wr.local_addr());
    t.note("the owned write half, of its peer", wr.peer_addr());
}

/// A stream that is closed both ways is connected no more: its read half
/// tells no peer, though it still tells where the stream was bound.
async fn a_read_half_tells_no_peer_once_both_ways_are_closed(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    let (rd, wr) = client.into_split();
    drop(wr);
    settle().await;
    t.note("the peer, with the write half dropped", rd.peer_addr());
    drop(server);
    settle().await;
    t.note("the peer, once it has closed too", rd.peer_addr());
    t.note("the stream itself", rd.local_addr());
}

/// Each half gives the stream it is a half of: what one sets on it, the
/// other finds.
async fn each_half_gives_the_stream(t: &mut Transcript) {
    let (mut client, _server) = tcp_pair().await;
    let (rd, wr) = client.split();
    let (read, write): (&net::TcpStream, &net::TcpStream) = (rd.as_ref(), wr.as_ref());
    t.note("the borrowed halves give one stream", ptr::eq(read, write));
    t.note("nodelay, by the read half", read.nodelay());
    t.note("set by the write half", write.set_nodelay(true));
    t.note("nodelay, by the read half again", read.nodelay());
    let (rd, wr) = client.into_split();
    let (read, write): (&net::TcpStream, &net::TcpStream) = (rd.as_ref(), wr.as_ref());
    t.note("the owned halves give one stream", ptr::eq(read, write));
    t.note("nodelay, by the write half", write.nodelay());
    t.note("unset by the read half", read.set_nodelay(false));
    t.note("nodelay, by the write half again", write.nodelay());
}

/// A shutdown through the borrowed write half ends writing on the stream
/// itself, so it lasts when the halves are gone. The read half reads on.
async fn shutdown_through_a_borrowed_write_half(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut rd, mut wr) = client.split();
    t.note("write", wr.write_all(b"last").await);
    t.note("shutdown", wr.shutdown().await);
    t.note("shutdown again", wr.shutdown().await);
    t.note("write after it", wr.write_all(b"more").await);
    let mut heard = Vec::new();
    let read = server.read_to_end(&mut heard).await;
    t.note("the peer reads to the end", read.map(|_| Bytes(&heard)));
    t.note("the peer writes", server.write_all(b"reply").await);
    let mut buf = [0; 16];
    let read = rd.read(&mut buf).await;
    t.note("the read half reads", read.map(|n| Bytes(&buf[..n])));
    let wrote = client.write_all(b"more").await;
    t.note("write through the stream, with the halves gone", wrote);
}

/// A shutdown through the owned write half is the end of writing, for the
/// half and for the stream that the halves reunite into.
async fn shutdown_through_an_owned_write_half(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (rd, mut wr) = client.into_split();
    t.note("shutdown", wr.shutdown().await);
    let mut buf = [0; 16];
    t.note("the peer reads", server.read(&mut buf).await);
    t.note("write after it", wr.write_all(b"more").await);
    t.note("flush", wr.flush().await);
    let mut client = wr.reunite(rd).unwrap();
    let wrote = client.write_all(b"more").await;
    t.note("write through the stream, reunited", wrote);
    t.note("the peer writes", server.write_all(b"reply").await);
    let read = client.read(&mut buf).await;
    t.note("the stream reads", read.map(|n| Bytes(&buf[..n])));
}

/// A shutdown through a write half of a stream that was reset is no error,
/// and leaves the reset for the read half to find.
async fn shutdown_through_a_write_half_of_a_reset_stream(t: &mut Transcript) {
    let mut stream = reset_stream().await;
    let (mut rd, mut wr) = stream.split();
    let mut buf = [0; 16];
    t.note("through the borrowed half", wr.shutdown().await);
    t.note("the borrowed read half then reads", rd.read(&mut buf).await);
    let (mut rd, mut wr) = reset_stream().await.into_split();
    t.note("through the owned half", wr.shutdown().await);
    t.note("the owned read half then reads", rd.read(&mut buf).await);
}

/// A reset is told once, to the half that asks first. The other half finds
/// a stream that is over: a broken pipe to write to, or no more to read.
async fn a_reset_is_told_to_the_half_that_asks_first(t: &mut Transcript) {
    let (mut rd, mut wr) = reset_stream().await.into_split();
    let mut buf = [0; 16];
    t.note("the read half, asking first", rd.read(&mut buf).await);
    t.note("the write half, after it", wr.write_all(b"more").await);
    let (mut rd, mut wr) = reset_stream().await.into_split();
    t.note("the write half, asking first", wr.write_all(b"more").await);
    t.note("the read half, after it", rd.read(&mut buf).await);
}

/// The borrowed halves read and write without waiting, as their stream
/// does.
async fn borrowed_halves_that_do_not_wait(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (rd, wr) = client.split();
    let mut buf = [0; 16];
    settle().await;
    t.note("try_read, with nothing sent", rd.try_read(&mut buf));
    t.note("try_write", wr.try_write(b"ping"));
    let read = server.read(&mut buf).await;
    t.note("the peer reads", read.map(|n| Bytes(&buf[..n])));
    server.write_all(b"hello world").await.unwrap();
    settle().await;
    let (mut first, mut rest) = ([0; 5], [0; 16]);
    let mut bufs = [IoSliceMut::new(&mut first), IoSliceMut::new(&mut rest)];
    t.note("try_read_vectored", rd.try_read_vectored(&mut bufs));
    t.note("the two buffers", (Bytes(first), Bytes(&rest[..6])));
    t.note("try_read, with all of it read", rd.try_read(&mut buf));
}

/// The owned halves read and write without waiting, up to the ends of the
/// stream: the end that the peer made, and the one of a shutdown.
async fn owned_halves_that_do_not_wait(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (rd, mut wr) = client.into_split();
    let mut buf = [0; 16];
    settle().await;
    t.note("try_read, with nothing sent", rd.try_read(&mut buf));
    t.note("try_write", wr.try_write(b"ping"));
    let read = server.read(&mut buf).await;
    t.note("the peer reads", read.map(|n| Bytes(&buf[..n])));
    server.write_all(b"pong").await.unwrap();
    drop(server);
    settle().await;
    t.note("readable", rd.readable().await);
    let (mut first, mut rest) = ([0; 2], [0; 16]);
    let mut bufs = [IoSliceMut::new(&mut first), IoSliceMut::new(&mut rest)];
    t.note("try_read_vectored", rd.try_read_vectored(&mut bufs));
    t.note("the two buffers", (Bytes(first), Bytes(&rest[..2])));
    t.note("try_read, at the end", rd.try_read(&mut buf));
    wr.shutdown().await.unwrap();
    settle().await;
    t.note("try_write, after a shutdown", wr.try_write(b"more"));
}

/// Either half tells the readiness of the stream, for whatever it is
/// asked about.
async fn readiness_through_borrowed_halves(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (rd, wr) = client.split();
    let (to_read, to_write) = (Interest::READABLE, Interest::WRITABLE);
    let either = to_read | to_write;
    settle().await;
    t.note("the write half, to write", wr.ready(to_write).await);
    t.note("writable", wr.writable().await);
    t.note("the read half, to read or write", rd.ready(either).await);
    t.note("readable, with nothing sent", soon(rd.readable()).await);
    t.note("the write half, to read", soon(wr.ready(to_read)).await);
    server.write_all(b"ping").await.unwrap();
    settle().await;
    t.note("readable, once the peer wrote", rd.readable().await);
    t.note("the read half, to read", rd.ready(to_read).await);
    t.note("the write half, to read or write", wr.ready(either).await);
}

/// The halves see the stream close, one way at a time. The way that the
/// peer closes shows at once, and the way of their own write half not
/// until both are closed.
async fn the_halves_see_the_stream_close_one_way_at_a_time(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    let (rd, wr) = client.into_split();
    let (peer_rd, peer_wr) = server.into_split();
    let either = Interest::READABLE | Interest::WRITABLE;
    settle().await;
    t.note("both ways open", wr.ready(either).await);
    drop(wr);
    settle().await;
    let (near, far) = (rd.ready(either).await, peer_rd.ready(either).await);
    t.note("closed one way, at the end that closed it", near);
    t.note("closed one way, at the other end", far);
    drop(peer_wr);
    settle().await;
    let (near, far) = (rd.ready(either).await, peer_rd.ready(either).await);
    t.note("closed both ways, at the one end", near);
    t.note("closed both ways, at the other end", far);
}

/// Tokio, from 1.54, takes a stream that it accepted to be readable until a
/// read finds otherwise, and so its read half says. Before that the read
/// half waited, as that of a stream that connected does.
async fn the_read_half_of_an_accepted_stream_starts_readable(t: &mut Transcript) {
    let (_client, mut server) = tcp_pair().await;
    let (rd, _wr) = server.split();
    let mut buf = [0; 16];
    settle().await;
    t.note("readable, with nothing sent", soon(rd.readable()).await);
    t.note("try_read", rd.try_read(&mut buf));
    t.note("readable, after that", soon(rd.readable()).await);
}

/// A stream that is full makes its write half wait, and not its read half.
/// The write half goes on once the peer has read.
async fn a_full_stream_makes_the_write_half_wait(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    let (mut rd, wr) = client.into_split();
    let taken = fill(&wr).await;
    t.note("try_write", wr.try_write(b"more"));
    let mut waiting = task::spawn(wr.writable());
    t.note("writable", waiting.poll());
    t.note("the peer writes", server.write_all(b"ping").await);
    let mut buf = [0; 16];
    let read = rd.read(&mut buf).await;
    t.note("the read half reads", read.map(|n| Bytes(&buf[..n])));
    let mut drained = vec![0; taken.len()];
    let read = server.read_exact(&mut drained).await;
    t.note("the peer reads all of it", read.map(|_| drained == taken));
    settle().await;
    t.note("the wait is woken", waiting.is_woken());
    t.note("writable, after that", waiting.poll());
    t.note("try_write, after that", wr.try_write(b"more"));
}

/// A peek through a read half waits for bytes and leaves them to be read:
/// through the borrowed half and the owned one, by `peek` and by
/// `poll_peek`.
async fn a_peek_through_a_read_half_takes_nothing(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let (mut rd, _wr) = client.split();
    let mut buf = [0; 16];
    let mut peeking = task::spawn(rd.peek(&mut buf));
    t.note("a peek with nothing sent", peeking.poll());
    server.write_all(b"hello").await.unwrap();
    settle().await;
    t.note("the peek is woken", peeking.is_woken());
    t.note("the peek", peeking.poll());
    drop(peeking);
    let mut seen = ReadBuf::new(&mut buf);
    let peeked = poll_fn(|cx| rd.poll_peek(cx, &mut seen)).await;
    t.note("poll_peek", peeked);
    t.note("what it has seen", Bytes(seen.filled()));
    let (mut rd, _wr) = client.into_split();
    let peeked = rd.peek(&mut buf).await;
    t.note("the owned half peeks", peeked.map(|n| Bytes(&buf[..n])));
    let mut seen = ReadBuf::new(&mut buf);
    let peeked = poll_fn(|cx| rd.poll_peek(cx, &mut seen)).await;
    t.note("its poll_peek", peeked);
    t.note("what that has seen", Bytes(seen.filled()));
    let read = rd.read(&mut buf).await;
    t.note("a read", read.map(|n| Bytes(&buf[..n])));
}

/// A write half writes from several buffers in one go, as its stream does,
/// and says that it can.
async fn a_write_half_writes_vectored(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let (mut rd, mut wr) = client.split();
    let (mut far_rd, mut far_wr) = server.into_split();
    let bufs = [IoSlice::new(b"ab"), IoSlice::new(b"cd")];
    let mut buf = [0; 16];
    t.note("the borrowed half says it can", wr.is_write_vectored());
    t.note("the borrowed half writes", wr.write_vectored(&bufs).await);
    let read = far_rd.read(&mut buf).await;
    t.note("the peer reads", read.map(|n| Bytes(&buf[..n])));
    t.note("the owned half says it can", far_wr.is_write_vectored());
    t.note("the owned half writes", far_wr.write_vectored(&bufs).await);
    let read = rd.read(&mut buf).await;
    t.note("the peer of that reads", read.map(|n| Bytes(&buf[..n])));
}

cases!(
    bytes_cross_through_borrowed_halves,
    borrowed_halves_work_at_once,
    owned_halves_work_in_two_tasks,
    a_read_that_waits_leaves_the_write_half_free,
    dropping_the_owned_write_half_ends_writing,
    dropping_the_write_half_of_a_full_stream_loses_nothing,
    dropping_the_owned_read_half_ends_nothing,
    dropping_both_owned_halves_with_bytes_unread,
    a_forgotten_write_half_shuts_nothing_down,
    forgetting_the_last_half_closes_the_stream,
    halves_of_one_stream_reunite,
    halves_of_two_streams_do_not_reunite,
    the_halves_tell_the_addresses_of_the_stream,
    a_read_half_tells_no_peer_once_both_ways_are_closed,
    each_half_gives_the_stream,
    shutdown_through_a_borrowed_write_half,
    shutdown_through_an_owned_write_half,
    shutdown_through_a_write_half_of_a_reset_stream,
    a_reset_is_told_to_the_half_that_asks_first,
    borrowed_halves_that_do_not_wait,
    owned_halves_that_do_not_wait,
    readiness_through_borrowed_halves,
    the_halves_see_the_stream_close_one_way_at_a_time,
    the_read_half_of_an_accepted_stream_starts_readable,
    a_full_stream_makes_the_write_half_wait,
    a_peek_through_a_read_half_takes_nothing,
    a_write_half_writes_vectored,
);
