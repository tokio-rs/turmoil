use bytes::{Buf, Bytes};
use std::{
    fmt::Debug,
    io::{self, Error, Result},
    net::SocketAddr,
    pin::Pin,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc, Mutex,
    },
    task::{ready, Context, Poll, Wake, Waker},
};
use tokio::{
    io::{AsyncRead, AsyncWrite, Interest, ReadBuf, Ready},
    runtime::Handle,
    sync::{mpsc, oneshot, Notify},
    time::sleep,
};

use crate::{
    envelope::{Envelope, Protocol, Segment, Syn},
    host::{is_same, SequencedSegment, StreamState},
    net::SocketPair,
    world::World,
    ToSocketAddrs, TRACING_TARGET,
};

use super::split_owned::{OwnedReadHalf, OwnedWriteHalf};

/// A simulated TCP stream between a local and a remote socket.
///
/// All methods must be called from a host within a Turmoil simulation.
#[derive(Debug)]
pub struct TcpStream {
    read_half: ReadHalf,
    write_half: WriteHalf,
}

struct PendingConnect {
    pair: SocketPair,
    syn_ack: oneshot::Receiver<()>,
    stream: Option<TcpStream>,
}

impl Drop for PendingConnect {
    fn drop(&mut self) {
        if self.stream.is_some() && self.syn_ack.try_recv().is_err() {
            World::current_if_set(|world| {
                world.current_host_mut().tcp.reset_stream(self.pair);
            });
        }
    }
}

impl TcpStream {
    pub(crate) fn new(
        pair: SocketPair,
        receiver: mpsc::Receiver<Bytes>,
        flow_control: BidiFlowControl,
    ) -> Self {
        let pair = Arc::new(pair);
        let read_half = ReadHalf {
            pair: pair.clone(),
            rx: Mutex::new(Rx {
                recv: receiver,
                buffer: None,
                is_closed: false,
            }),
            flow_control: flow_control.read,
            waiters: Arc::default(),
        };

        let write_half = WriteHalf {
            pair,
            is_shutdown: false,
            flow_control: flow_control.write,
            waiters: Arc::default(),
        };

        Self {
            read_half,
            write_half,
        }
    }

    /// Opens a TCP connection to a remote host.
    pub async fn connect<A: ToSocketAddrs>(addr: A) -> Result<TcpStream> {
        let (ack, syn_ack) = oneshot::channel();

        let (pair, rx, bidi) = World::current(|world| {
            let dst = addr.to_socket_addr(&world.dns)?;

            let pair = {
                let host = world.current_host_mut();
                let mut local_addr = SocketAddr::new(host.addr, host.assign_ephemeral_port());
                if dst.ip().is_loopback() {
                    local_addr.set_ip(dst.ip());
                }

                SocketPair::new(local_addr, dst)
            };

            let syn = Protocol::Tcp(Segment::Syn(Syn { ack }));
            if !is_same(pair.local, pair.remote) {
                world.send_message(pair.local, pair.remote, syn)?;
            } else {
                send_loopback(pair.local, pair.remote, syn);
            };

            let (rx, bidi) = world.current_host_mut().tcp.new_stream(pair);
            Ok::<_, Error>((pair, rx, bidi))
        })?;

        let mut pending = PendingConnect {
            pair,
            syn_ack,
            stream: Some(TcpStream::new(pair, rx, bidi)),
        };

        (&mut pending.syn_ack).await.map_err(|_| {
            io::Error::new(io::ErrorKind::ConnectionRefused, pair.remote.to_string())
        })?;

        tracing::trace!(target: TRACING_TARGET, src = ?pair.remote, dst = ?pair.local, protocol = %"TCP SYN-ACK", "Recv");

        Ok(pending.stream.take().expect("stream already taken"))
    }

    /// Read available data into the buffers in order without waiting.
    ///
    /// Returns the total bytes read, which may fill only part of the buffers,
    /// or `WouldBlock` if no data is available. `Ok(0)` indicates EOF or that
    /// all supplied buffers are empty.
    pub fn try_read_vectored(&self, bufs: &mut [io::IoSliceMut<'_>]) -> Result<usize> {
        self.read_half.try_read_vectored(bufs)
    }

    /// Try to write a buffer to the stream, returning how many bytes were
    /// written.
    ///
    /// The function will attempt to write the entire contents of `buf`, but
    /// only part of the buffer may be written.
    ///
    /// This function is usually paired with `writable()`.
    ///
    /// # Return
    ///
    /// If data is successfully written, `Ok(n)` is returned, where `n` is the
    /// number of bytes written. If the stream is not ready to write data,
    /// `Err(io::ErrorKind::WouldBlock)` is returned.
    pub fn try_write(&self, buf: &[u8]) -> Result<usize> {
        self.write_half.try_write(buf)
    }

    /// Returns the local address that this stream is bound to.
    pub fn local_addr(&self) -> Result<SocketAddr> {
        Ok(self.read_half.pair.local)
    }

    /// Returns the remote address that this stream is connected to.
    pub fn peer_addr(&self) -> Result<SocketAddr> {
        Ok(self.read_half.pair.remote)
    }

    pub(crate) fn reunite(read_half: ReadHalf, write_half: WriteHalf) -> Self {
        Self {
            read_half,
            write_half,
        }
    }

    /// Waits for the socket to become writable.
    ///
    /// This function is equivalent to `ready(Interest::WRITABLE)` and is usually
    /// paired with `try_write()`. Unlike tokio, which returns `Ok(())` and leaves
    /// the failure to `try_write()`, this fails with `BrokenPipe` once the stream
    /// is shut down or reset.
    ///
    /// # Cancel safety
    ///
    /// This method is cancel safe. Once a readiness event occurs, the method
    /// will continue to return immediately until the readiness event is
    /// consumed by an attempt to write that fails with `WouldBlock` or
    /// `Poll::Pending`.
    pub async fn writable(&self) -> Result<()> {
        self.write_half
            .waiters
            .wait_for(|| self.write_half.poll_writable())
            .await
    }

    /// Splits a `TcpStream` into a read half and a write half, which can be used
    /// to read and write the stream concurrently.
    ///
    /// **Note:** Dropping the write half will shut down the write half of the TCP
    /// stream. This is equivalent to calling [`shutdown()`] on the `TcpStream`.
    ///
    /// [`shutdown()`]: fn@tokio::io::AsyncWriteExt::shutdown
    pub fn into_split(self) -> (OwnedReadHalf, OwnedWriteHalf) {
        (
            OwnedReadHalf {
                inner: self.read_half,
            },
            OwnedWriteHalf {
                inner: self.write_half,
            },
        )
    }

    /// Has no effect in turmoil. API parity with
    /// https://docs.rs/tokio/latest/tokio/net/struct.TcpStream.html#method.set_nodelay
    pub fn set_nodelay(&self, _nodelay: bool) -> Result<()> {
        Ok(())
    }

    /// Waits for any of the requested readiness states, without consuming
    /// buffered data.
    ///
    /// As in tokio, only flags for the requested interests are reported. The
    /// peer closing its write half is reported as `READ_CLOSED`, even while
    /// unread data is still queued ahead of the close. A reset reports
    /// `READ_CLOSED` and `WRITE_CLOSED` for the corresponding interests.
    ///
    /// Only `READABLE`, `WRITABLE`, and their combination are supported. Other
    /// interests return an [`io::ErrorKind::InvalidInput`] error.
    ///
    /// # Cancel safety
    ///
    /// This method is cancel safe.
    pub async fn ready(&self, interest: Interest) -> Result<Ready> {
        loop {
            let readable = self.read_half.waiters.notify.notified();
            let writable = self.write_half.waiters.notify.notified();
            tokio::pin!(readable, writable);
            // Register before checking either source, including when the
            // other interest makes ready() complete immediately.
            if interest.is_readable() {
                readable.as_mut().enable();
            }
            if interest.is_writable() {
                writable.as_mut().enable();
            }
            if let Poll::Ready(result) = self.poll_ready(interest) {
                return result;
            }
            tokio::select! {
                biased;
                _ = readable, if interest.is_readable() => {}
                _ = writable, if interest.is_writable() => {}
            }
        }
    }

    /// Waits for the socket to become readable.
    ///
    /// This function is equivalent to `ready(Interest::READABLE)` and is usually
    /// paired with `try_read_vectored()`. As in tokio, it also completes once
    /// the peer has closed or reset the connection, leaving the EOF or error
    /// to the read that follows.
    ///
    /// # Cancel safety
    ///
    /// This method is cancel safe. Once a readiness event occurs, the method
    /// will continue to return immediately until the readiness event is
    /// consumed by an attempt to read that fails with `WouldBlock` or
    /// `Poll::Pending`.
    pub async fn readable(&self) -> Result<()> {
        self.ready(Interest::READABLE).await.map(|_| ())
    }

    /// Polls for read readiness. See [`Self::readable`].
    ///
    /// Across calls to `poll_read_ready`, `poll_peek`, and `AsyncRead::poll_read`,
    /// only the most recent waker is retained. Async waiters are independent.
    pub fn poll_read_ready(&self, cx: &mut Context<'_>) -> Poll<Result<()>> {
        self.read_half.waiters.register_poll(cx.waker());
        self.poll_ready(Interest::READABLE).map_ok(|_| ())
    }

    /// Polls for write readiness. See [`Self::writable`].
    ///
    /// Across calls to `poll_write_ready` and `AsyncWrite::poll_write`, only the
    /// most recent waker is retained. Async waiters are independent.
    pub fn poll_write_ready(&self, cx: &mut Context<'_>) -> Poll<Result<()>> {
        self.write_half.waiters.register_poll(cx.waker());
        self.write_half.poll_writable()
    }

    fn poll_ready(&self, interest: Interest) -> Poll<Result<Ready>> {
        if interest != Interest::READABLE
            && interest != Interest::WRITABLE
            && interest != (Interest::READABLE | Interest::WRITABLE)
        {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "only readable and writable interests are supported",
            )));
        }

        let mut ready = Ready::EMPTY;

        if interest.is_readable() {
            // FIN and RST both drop the channel sender, which wakes the read
            // side, so read interest must not claim the socket's reset waker.
            let state =
                World::current(|world| world.current_host().tcp.stream_state(*self.read_half.pair));
            if state != StreamState::Open {
                ready |= Ready::READABLE | Ready::READ_CLOSED;
            } else if let Poll::Ready(read) = self.read_half.poll_read_ready() {
                read?;
                ready |= Ready::READABLE;
            }
        }
        if interest.is_writable() {
            if let Poll::Ready(write) = self.write_half.poll_writable() {
                ready |= match write {
                    Ok(()) => Ready::WRITABLE,
                    Err(_) => Ready::WRITE_CLOSED,
                };
            }
        }

        if ready.is_empty() {
            Poll::Pending
        } else {
            Poll::Ready(Ok(ready))
        }
    }

    /// Receives data on the socket from the remote address to which it is
    /// connected, without removing that data from the queue. On success,
    /// returns the number of bytes peeked.
    ///
    /// Successive calls return the same data.
    pub async fn peek(&self, buf: &mut [u8]) -> Result<usize> {
        self.read_half.peek(buf).await
    }

    /// Attempts to receive data on the socket, without removing that data from
    /// the queue, registering the current task for wakeup if data is not yet
    /// available.
    pub fn poll_peek(&self, cx: &mut Context<'_>, buf: &mut ReadBuf) -> Poll<Result<usize>> {
        self.read_half.poll_peek(cx, buf)
    }
}

pub(crate) struct ReadHalf {
    pub(crate) pair: Arc<SocketPair>,
    rx: Mutex<Rx>,
    flow_control: Arc<FlowControl>,
    waiters: Arc<WakerSet>,
}

struct Rx {
    recv: mpsc::Receiver<Bytes>,
    /// The remaining bytes of a received data segment.
    ///
    /// This is used to support read impls by stashing available bytes for
    /// subsequent reads.
    buffer: Option<Bytes>,
    /// FIN received, EOF for reads.
    is_closed: bool,
}

impl ReadHalf {
    pub(crate) fn try_read_vectored(&self, bufs: &mut [io::IoSliceMut<'_>]) -> Result<usize> {
        let mut rx = self.rx.lock().unwrap();
        let mut n = 0;
        let mut index = 0;
        let mut filled = 0;
        loop {
            if rx.is_closed {
                return Ok(n);
            }
            if rx.buffer.is_none() {
                match rx.recv.try_recv() {
                    Ok(bytes) => {
                        tracing::trace!(target: TRACING_TARGET, src = ?self.pair.remote, dst = ?self.pair.local, protocol = %SequencedSegment::Data(bytes.clone()), "Recv");
                        self.flow_control.release();
                        rx.buffer = Some(bytes);
                    }
                    Err(_) if n > 0 => return Ok(n),
                    Err(mpsc::error::TryRecvError::Empty) => {
                        return Err(io::ErrorKind::WouldBlock.into());
                    }
                    Err(mpsc::error::TryRecvError::Disconnected) => {
                        let state = World::current(|world| {
                            world.current_host().tcp.stream_state(*self.pair)
                        });
                        if state == StreamState::ReadClosed {
                            rx.is_closed = true;
                            return Ok(n);
                        }
                        return Err(io::Error::new(
                            io::ErrorKind::ConnectionReset,
                            "Connection reset",
                        ));
                    }
                }
            }
            let bytes = rx.buffer.as_mut().unwrap();
            while index < bufs.len() {
                let buf = &mut bufs[index];
                let len = bytes.len().min(buf.len() - filled);
                buf[filled..filled + len].copy_from_slice(&bytes[..len]);
                bytes.advance(len);
                n += len;
                filled += len;
                if filled == buf.len() {
                    index += 1;
                    filled = 0;
                }
                if bytes.is_empty() {
                    break;
                }
            }
            if bytes.is_empty() {
                rx.buffer = None;
            }
            if index == bufs.len() {
                return Ok(n);
            }
        }
    }

    fn poll_read_priv(&self, cx: &mut Context<'_>, buf: &mut ReadBuf) -> Poll<Result<()>> {
        if buf.capacity() == 0 {
            return Poll::Ready(Ok(()));
        }

        self.waiters.register_poll(cx.waker());
        let mut rx = self.rx.lock().unwrap();
        ready!(self.poll_fill(&mut rx))?;
        if let Some(bytes) = rx.buffer.take() {
            rx.buffer = Self::put_slice(bytes, buf);
        }

        Poll::Ready(Ok(()))
    }

    /// Put bytes in `buf` based on the minimum of `avail` and its remaining
    /// capacity.
    ///
    /// Returns an optional `Bytes` containing any remainder of `avail` that was
    /// not consumed.
    fn put_slice(mut avail: Bytes, buf: &mut ReadBuf) -> Option<Bytes> {
        let amt = std::cmp::min(avail.len(), buf.remaining());

        buf.put_slice(&avail[..amt]);
        avail.advance(amt);

        if avail.is_empty() {
            None
        } else {
            Some(avail)
        }
    }

    pub(crate) fn poll_peek(&self, cx: &mut Context<'_>, buf: &mut ReadBuf) -> Poll<Result<usize>> {
        self.waiters.register_poll(cx.waker());
        self.poll_peek_priv(buf)
    }

    fn poll_peek_priv(&self, buf: &mut ReadBuf) -> Poll<Result<usize>> {
        if buf.capacity() == 0 {
            return Poll::Ready(Ok(0));
        }

        let mut rx = self.rx.lock().unwrap();
        ready!(self.poll_fill(&mut rx))?;
        let Some(bytes) = &rx.buffer else {
            return Poll::Ready(Ok(0));
        };
        let len = std::cmp::min(bytes.len(), buf.remaining());
        buf.put_slice(&bytes[..len]);

        Poll::Ready(Ok(len))
    }

    pub(crate) async fn peek(&self, buf: &mut [u8]) -> Result<usize> {
        let mut buf = ReadBuf::new(buf);
        self.waiters
            .wait_for(|| self.poll_peek_priv(&mut buf))
            .await
    }

    fn poll_read_ready(&self) -> Poll<Result<()>> {
        let mut rx = self.rx.lock().unwrap();
        self.poll_fill(&mut rx)
    }

    /// Stashes the next in-order segment in `rx.buffer` unless one is already
    /// there or EOF has been seen.
    fn poll_fill(&self, rx: &mut Rx) -> Poll<Result<()>> {
        if rx.is_closed || rx.buffer.is_some() {
            return Poll::Ready(Ok(()));
        }

        if let SequencedSegment::Data(bytes) = ready!(self.poll_recv(rx))? {
            rx.buffer = Some(bytes);
        }

        Poll::Ready(Ok(()))
    }

    fn poll_recv(&self, rx: &mut Rx) -> Poll<Result<SequencedSegment>> {
        let waker = Waker::from(self.waiters.clone());
        let mut cx = Context::from_waker(&waker);
        let segment = match ready!(rx.recv.poll_recv(&mut cx)) {
            Some(bytes) => {
                self.flow_control.release();
                SequencedSegment::Data(bytes)
            }
            None => {
                let state =
                    World::current(|world| world.current_host().tcp.stream_state(*self.pair));
                if state != StreamState::ReadClosed {
                    return Poll::Ready(Err(io::Error::new(
                        io::ErrorKind::ConnectionReset,
                        "Connection reset",
                    )));
                }
                rx.is_closed = true;
                SequencedSegment::Fin
            }
        };

        tracing::trace!(target: TRACING_TARGET, src = ?self.pair.remote, dst = ?self.pair.local, protocol = %segment, "Recv");

        Poll::Ready(Ok(segment))
    }
}

impl Debug for ReadHalf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ReadHalf")
            .field("pair", &self.pair)
            .field("is_closed", &self.rx.lock().unwrap().is_closed)
            .finish()
    }
}

pub(crate) struct WriteHalf {
    pub(crate) pair: Arc<SocketPair>,
    /// FIN sent, closed for writes
    is_shutdown: bool,
    flow_control: Arc<FlowControl>,
    waiters: Arc<WakerSet>,
}

/// Tasks waiting on one half of a stream.
///
/// The sources a half waits on (the mpsc receiver, flow-control credits, the
/// host's reset waker) each hold a single waker, so a waker for the set is
/// registered with them instead. Notify owns the async registrations and
/// removes them when futures complete or are cancelled. Poll-based operations
/// share a separate, single waker, matching Tokio's poll_* contract.
#[derive(Default)]
struct WakerSet {
    notify: Notify,
    poll_waker: Mutex<Option<Waker>>,
}

impl WakerSet {
    fn register_poll(&self, waker: &Waker) {
        let mut slot = self.poll_waker.lock().unwrap();
        match slot.as_mut() {
            Some(current) => current.clone_from(waker),
            None => *slot = Some(waker.clone()),
        }
    }

    async fn wait_for<T>(&self, mut poll: impl FnMut() -> Poll<Result<T>>) -> Result<T> {
        loop {
            let notified = self.notify.notified();
            tokio::pin!(notified);
            // Enabling before the readiness check prevents a lost notification
            // between the check and awaiting the notification.
            notified.as_mut().enable();
            if let Poll::Ready(result) = poll() {
                return result;
            }
            notified.await;
        }
    }
}

impl Wake for WakerSet {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        let poll_waker = self.poll_waker.lock().unwrap().take();
        // Invoke task wakers after releasing the dispatcher lock.
        self.notify.notify_waiters();
        if let Some(waker) = poll_waker {
            waker.wake();
        }
    }
}

impl WriteHalf {
    fn try_write(&self, buf: &[u8]) -> Result<usize> {
        if self.is_shutdown {
            return Err(io::Error::new(io::ErrorKind::BrokenPipe, "Broken pipe"));
        }

        if buf.remaining() == 0 {
            return Ok(0);
        }

        World::current(|world| {
            // A reset is terminal even when the peer never returned credits.
            if world.current_host().tcp.stream_state(*self.pair) == StreamState::Reset {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "Broken pipe"));
            }
            if !self.flow_control.try_acquire() {
                return Err(io::Error::new(
                    io::ErrorKind::WouldBlock,
                    "send buffer full",
                ));
            }
            let bytes = Bytes::copy_from_slice(buf);
            let len = bytes.len();
            let seq = self.seq(world)?;
            self.send(world, Segment::Data(seq, bytes))?;
            Ok(len)
        })
    }

    fn poll_writable(&self) -> Poll<Result<()>> {
        if self.is_shutdown {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Broken pipe",
            )));
        }

        let waker = Waker::from(self.waiters.clone());
        let mut cx = Context::from_waker(&waker);
        let state = World::current(|world| {
            world
                .current_host_mut()
                .tcp
                .poll_stream_state(*self.pair, &mut cx)
        });
        if state == StreamState::Reset {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "Broken pipe",
            )));
        }

        if self.flow_control.has_credits() {
            return Poll::Ready(Ok(()));
        }
        self.flow_control.register_waker(cx.waker().clone());
        Poll::Pending
    }

    fn poll_shutdown_priv(&mut self) -> Poll<Result<()>> {
        if self.is_shutdown {
            return Poll::Ready(Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "Socket is not connected",
            )));
        }

        let res = World::current(|world| {
            let seq = self.seq(world)?;
            self.send(world, Segment::Fin(seq))?;

            self.is_shutdown = true;

            Ok(())
        });

        Poll::Ready(res)
    }

    // If a seq is not assignable the connection has been reset by the
    // peer.
    fn seq(&self, world: &mut World) -> Result<u64> {
        world
            .current_host_mut()
            .tcp
            .assign_send_seq(*self.pair)
            .ok_or_else(|| io::Error::new(io::ErrorKind::BrokenPipe, "Broken pipe"))
    }

    fn send(&self, world: &mut World, segment: Segment) -> Result<()> {
        let message = Protocol::Tcp(segment);
        if is_same(self.pair.local, self.pair.remote) {
            send_loopback(self.pair.local, self.pair.remote, message);
        } else {
            world.send_message(self.pair.local, self.pair.remote, message)?;
        }
        Ok(())
    }
}

fn send_loopback(src: SocketAddr, dst: SocketAddr, message: Protocol) {
    // Check for a runtime before spawning as this code is hit in the drop path
    // as streams attempt to send FINs.
    // TODO: Investigate drop ordering within the Sim to ensure things are unrolling
    // as expected.
    if Handle::try_current().is_err() {
        return;
    }

    tokio::spawn(async move {
        // FIXME: Forces delivery on the next step which better aligns with the
        // remote networking behavior.
        // https://github.com/tokio-rs/turmoil/issues/132
        let tick_duration = World::current(|world| world.tick_duration);
        sleep(tick_duration).await;

        World::current(|world| {
            if let Err(rst) =
                world
                    .current_host_mut()
                    .receive_from_network(Envelope { src, dst, message })
            {
                _ = world.current_host_mut().receive_from_network(Envelope {
                    src: dst,
                    dst: src,
                    message: rst,
                });
            }
        })
    });
}

/// Bidirectional flow control for a TCP connection.
///
/// Wraps both directional `FlowControl` instances so they can be
/// managed as a single unit and inverted for the accepting side.
#[derive(Clone, Debug)]
pub(crate) struct BidiFlowControl {
    write: Arc<FlowControl>,
    read: Arc<FlowControl>,
}

impl BidiFlowControl {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            write: Arc::new(FlowControl::new(capacity)),
            read: Arc::new(FlowControl::new(capacity)),
        }
    }

    pub(crate) fn invert(self) -> Self {
        Self {
            write: self.read,
            read: self.write,
        }
    }
}

/// End-to-end flow control for a single TCP stream direction.
///
/// Shared between the sender's `WriteHalf` and receiver's `ReadHalf` via
/// `Arc`. Credits are initialized to the mpsc channel capacity so the
/// invariant `credits + segments_in_flight = capacity` holds.
pub(crate) struct FlowControl {
    credits: AtomicUsize,
    waker: Mutex<Option<Waker>>,
}

impl FlowControl {
    fn new(capacity: usize) -> Self {
        Self {
            credits: AtomicUsize::new(capacity),
            waker: Mutex::new(None),
        }
    }

    fn try_acquire(&self) -> bool {
        // Use CAS directly to support the older compiler pinned in CI.
        let mut credits = self.credits.load(Ordering::Acquire);
        while let Some(remaining) = credits.checked_sub(1) {
            match self.credits.compare_exchange_weak(
                credits,
                remaining,
                Ordering::AcqRel,
                Ordering::Acquire,
            ) {
                Ok(_) => return true,
                Err(actual) => credits = actual,
            }
        }
        false
    }

    fn release(&self) {
        self.credits.fetch_add(1, Ordering::Release);
        if let Some(waker) = self.waker.lock().unwrap().take() {
            waker.wake();
        }
    }

    fn register_waker(&self, waker: Waker) {
        *self.waker.lock().unwrap() = Some(waker);
    }

    fn has_credits(&self) -> bool {
        self.credits.load(Ordering::Acquire) > 0
    }
}

impl Debug for FlowControl {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FlowControl")
            .field("credits", &self.credits.load(Ordering::Relaxed))
            .finish()
    }
}

impl Debug for WriteHalf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WriteHalf")
            .field("pair", &self.pair)
            .field("is_shutdown", &self.is_shutdown)
            .finish()
    }
}

impl AsyncRead for ReadHalf {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf,
    ) -> Poll<Result<()>> {
        self.poll_read_priv(cx, buf)
    }
}

impl AsyncRead for TcpStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf,
    ) -> Poll<Result<()>> {
        Pin::new(&mut self.read_half).poll_read(cx, buf)
    }
}

impl AsyncWrite for WriteHalf {
    fn poll_write(self: Pin<&mut Self>, cx: &mut Context<'_>, buf: &[u8]) -> Poll<Result<usize>> {
        // A zero-length send never blocks on a full send buffer.
        if !buf.is_empty() {
            self.waiters.register_poll(cx.waker());
            ready!(self.poll_writable())?;
        }
        Poll::Ready(self.try_write(buf))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<Result<()>> {
        self.poll_shutdown_priv()
    }
}

impl AsyncWrite for TcpStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<Result<usize>> {
        Pin::new(&mut self.write_half).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.write_half).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<()>> {
        Pin::new(&mut self.write_half).poll_shutdown(cx)
    }
}

impl Drop for ReadHalf {
    fn drop(&mut self) {
        World::current_if_set(|world| {
            // RFC 9293 §3.10.4 requires RST on close with unread data so the
            // peer knows bytes were lost, including out-of-order bytes.
            let rx = self.rx.get_mut().unwrap();
            let has_unread = !rx.is_closed
                && (rx.buffer.is_some()
                    || rx.recv.try_recv().is_ok()
                    || world.current_host_mut().tcp.has_buffered_data(*self.pair));

            if has_unread {
                let pair = *self.pair;
                let message = Protocol::Tcp(Segment::Rst);
                if is_same(pair.local, pair.remote) {
                    send_loopback(pair.local, pair.remote, message);
                } else {
                    let _ = world.send_message(pair.local, pair.remote, message);
                }
                // Tear down locally so the sibling WriteHalf drop does not
                // also send a FIN — seq() will return Err after the socket
                // is gone.
                world.current_host_mut().tcp.reset_stream(pair);
                return;
            }

            world.current_host_mut().tcp.close_stream_half(*self.pair);
        })
    }
}

impl Drop for WriteHalf {
    fn drop(&mut self) {
        World::current_if_set(|world| {
            // skip sending Fin if the write half is already shutdown
            if !self.is_shutdown {
                if let Ok(seq) = self.seq(world) {
                    let _ = self.send(world, Segment::Fin(seq));
                }
            }
            world.current_host_mut().tcp.close_stream_half(*self.pair);
        })
    }
}
