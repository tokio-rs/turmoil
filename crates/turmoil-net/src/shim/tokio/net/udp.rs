//! Drop-in replacement for [`tokio::net::UdpSocket`].

use std::future::poll_fn;
use std::io;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::task::{ready, Context, Poll, Waker};

use tokio::io::{Interest, ReadBuf, Ready};

use crate::kernel::{Addr, Fd, SocketOption, SocketOptionKind, Type};
use crate::shim::tokio::net::tcp::stream::to_ready;
use crate::shim::tokio::net::wait::Direction;
use crate::shim::tokio::net::ToSocketAddrs;
use crate::{sys, sys_if_installed};

#[derive(Debug)]
pub struct UdpSocket {
    fd: Fd,
    read: Direction,
}

impl UdpSocket {
    pub async fn bind<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let addr = addr.to_socket_addr()?;
        let fd = sys(|k| k.bind(&Addr::Inet(addr), Type::Dgram))?;
        Ok(Self {
            fd,
            read: Direction::new(),
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        match sys(|k| k.local_addr(self.fd))? {
            Addr::Inet(sa) => Ok(sa),
            Addr::Unix(_) => panic!("UdpSocket is Addr::Inet"),
        }
    }

    pub fn peer_addr(&self) -> io::Result<SocketAddr> {
        match sys(|k| k.peer_addr(self.fd))? {
            Addr::Inet(sa) => Ok(sa),
            Addr::Unix(_) => panic!("UdpSocket is Addr::Inet"),
        }
    }

    /// Select a peer and filter incoming datagrams to that peer.
    ///
    /// Link-local IPv6 peers need a scope ID, unless the socket is
    /// bound to a link-local interface address. A wildcard-bound socket
    /// connecting to an unscoped link-local peer returns `InvalidInput`.
    pub async fn connect<A: ToSocketAddrs>(&self, addr: A) -> io::Result<()> {
        let addr = addr.to_socket_addr()?;
        poll_fn(|cx| sys(|k| k.poll_connect(self.fd, cx, &Addr::Inet(addr)))).await
    }

    pub async fn send_to<A: ToSocketAddrs>(&self, buf: &[u8], target: A) -> io::Result<usize> {
        let target = target.to_socket_addr()?;
        poll_fn(|cx| sys(|k| k.poll_send_to(self.fd, cx, buf, &Addr::Inet(target)))).await
    }

    pub async fn send(&self, buf: &[u8]) -> io::Result<usize> {
        poll_fn(|cx| sys(|k| k.poll_send(self.fd, cx, buf))).await
    }

    pub async fn recv_from(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        self.recv_io(|cx| {
            let mut rb = ReadBuf::new(buf);
            let from = ready!(sys(|k| k.poll_recv_from(self.fd, cx, &mut rb)))?;
            Poll::Ready(Ok((rb.filled().len(), inet(from))))
        })
        .await
    }

    pub async fn recv(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.recv_io(|cx| sys(|k| k.poll_recv(self.fd, cx, buf)))
            .await
    }

    pub async fn peek_from(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        self.recv_io(|cx| {
            let mut rb = ReadBuf::new(buf);
            let from = ready!(sys(|k| k.poll_peek_from(self.fd, cx, &mut rb)))?;
            Poll::Ready(Ok((rb.filled().len(), inet(from))))
        })
        .await
    }

    /// Wait for read readiness, then run `op`, as tokio's `async_io`
    /// does. The kernel sees only the fan-out waker, so a cancelled
    /// receive leaves no task waker behind.
    async fn recv_io<T>(
        &self,
        mut op: impl FnMut(&mut Context<'_>) -> Poll<io::Result<T>>,
    ) -> io::Result<T> {
        let waiter = self.read.waiter();
        poll_fn(|cx| {
            waiter.set(cx.waker());
            let mut fan_out = Context::from_waker(self.read.waker());
            self.poll_recv_io(|| op(&mut fan_out))
        })
        .await
    }

    /// Run `op` once cached read readiness allows it, clearing readiness
    /// if `op` would block.
    fn poll_recv_io<T>(&self, op: impl FnOnce() -> Poll<io::Result<T>>) -> Poll<io::Result<T>> {
        ready!(self.poll_ready(Interest::READABLE))?;
        self.read.track_io(op())
    }

    /// Like [`Self::poll_recv_io`], reporting `WouldBlock` instead of
    /// parking.
    fn try_recv_io<T>(&self, op: impl FnOnce() -> Poll<io::Result<T>>) -> io::Result<T> {
        match self.poll_recv_io(op) {
            Poll::Ready(result) => result,
            Poll::Pending => Err(io::ErrorKind::WouldBlock.into()),
        }
    }

    pub fn try_send(&self, buf: &[u8]) -> io::Result<usize> {
        unwrap_try(sys(|k| k.poll_send(self.fd, &mut noop_cx(), buf)))
    }

    pub fn try_send_to(&self, buf: &[u8], target: SocketAddr) -> io::Result<usize> {
        unwrap_try(sys(|k| {
            k.poll_send_to(self.fd, &mut noop_cx(), buf, &Addr::Inet(target))
        }))
    }

    pub fn try_recv(&self, buf: &mut [u8]) -> io::Result<usize> {
        self.try_recv_io(|| sys(|k| k.poll_recv(self.fd, &mut noop_cx(), buf)))
    }

    pub fn try_recv_from(&self, buf: &mut [u8]) -> io::Result<(usize, SocketAddr)> {
        let mut rb = ReadBuf::new(buf);
        let from =
            self.try_recv_io(|| sys(|k| k.poll_recv_from(self.fd, &mut noop_cx(), &mut rb)))?;
        Ok((rb.filled().len(), inet(from)))
    }

    /// Waits for any of the requested ready states. Sends never block,
    /// so the socket is always writable.
    pub async fn ready(&self, interest: Interest) -> io::Result<Ready> {
        let waiter = (interest.is_readable() || interest.is_error()).then(|| self.read.waiter());
        poll_fn(|cx| {
            if let Some(waiter) = &waiter {
                waiter.set(cx.waker());
            }
            self.poll_ready(interest)
        })
        .await
    }

    /// Waits for read readiness, cached until a receive would block.
    pub async fn readable(&self) -> io::Result<()> {
        self.ready(Interest::READABLE).await.map(|_| ())
    }

    /// Waits until a send would not block, which is immediately.
    pub async fn writable(&self) -> io::Result<()> {
        self.ready(Interest::WRITABLE).await.map(|_| ())
    }

    pub fn poll_recv_ready(&self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.read
            .poll(cx, |_| self.poll_ready(Interest::READABLE))
            .map_ok(|_| ())
    }

    pub fn poll_send_ready(&self, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.poll_ready(Interest::WRITABLE).map_ok(|_| ())
    }

    fn poll_ready(&self, interest: Interest) -> Poll<io::Result<Ready>> {
        let ready = sys(|k| {
            let mut readiness = k.readiness(self.fd)?;
            readiness.readable = self.read.cache_ready(readiness.readable);
            let ready = to_ready(readiness, interest);
            if ready.is_empty() && (interest.is_readable() || interest.is_error()) {
                k.register_read_waker(self.fd, self.read.waker())?;
            }
            Ok(ready)
        });
        match ready {
            Ok(ready) if ready.is_empty() => Poll::Pending,
            ready => Poll::Ready(ready),
        }
    }

    pub fn set_broadcast(&self, on: bool) -> io::Result<()> {
        sys(|k| k.set_option(self.fd, SocketOption::Broadcast(on)))
    }

    pub fn broadcast(&self) -> io::Result<bool> {
        match sys(|k| k.get_option(self.fd, SocketOptionKind::Broadcast))? {
            SocketOption::Broadcast(v) => Ok(v),
            _ => unreachable!(),
        }
    }

    /// Whether this socket's IPv4 multicast sends are copied locally.
    /// Enabled by default.
    pub fn multicast_loop_v4(&self) -> io::Result<bool> {
        match sys(|k| k.get_option(self.fd, SocketOptionKind::IpMulticastLoop))? {
            SocketOption::IpMulticastLoop(v) => Ok(v),
            _ => unreachable!(),
        }
    }

    pub fn set_multicast_loop_v4(&self, on: bool) -> io::Result<()> {
        sys(|k| k.set_option(self.fd, SocketOption::IpMulticastLoop(on)))
    }

    /// Whether this socket's IPv6 multicast sends are copied locally.
    /// Enabled by default.
    pub fn multicast_loop_v6(&self) -> io::Result<bool> {
        match sys(|k| k.get_option(self.fd, SocketOptionKind::Ipv6MulticastLoop))? {
            SocketOption::Ipv6MulticastLoop(v) => Ok(v),
            _ => unreachable!(),
        }
    }

    pub fn set_multicast_loop_v6(&self, on: bool) -> io::Result<()> {
        sys(|k| k.set_option(self.fd, SocketOption::Ipv6MulticastLoop(on)))
    }

    /// IPv4 multicast TTL, initially 1. Zero restricts delivery to
    /// local delivery. On the shared link, local copies require multicast
    /// looping; output through the loopback device is delivered directly.
    pub fn multicast_ttl_v4(&self) -> io::Result<u32> {
        match sys(|k| k.get_option(self.fd, SocketOptionKind::IpMulticastTtl))? {
            SocketOption::IpMulticastTtl(v) => Ok(v as u32),
            _ => unreachable!(),
        }
    }

    pub fn set_multicast_ttl_v4(&self, ttl: u32) -> io::Result<()> {
        let ttl = ttl
            .try_into()
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        sys(|k| k.set_option(self.fd, SocketOption::IpMulticastTtl(ttl)))
    }

    /// Join an IPv4 multicast group on the interface owning `interface`.
    /// `0.0.0.0` selects the default multicast route, independently of
    /// the socket's bind address. Addresses on the shared link are aliases.
    /// Joining the same group/interface again returns `AddrInUse`.
    pub fn join_multicast_v4(&self, multiaddr: Ipv4Addr, interface: Ipv4Addr) -> io::Result<()> {
        sys(|k| {
            k.set_option(
                self.fd,
                SocketOption::IpAddMembership {
                    group: multiaddr,
                    iface: interface,
                },
            )
        })
    }

    /// Leave the group on the selected interface, preserving memberships
    /// on other interfaces. Returns `AddrNotAvailable` if not joined.
    pub fn leave_multicast_v4(&self, multiaddr: Ipv4Addr, interface: Ipv4Addr) -> io::Result<()> {
        sys(|k| {
            k.set_option(
                self.fd,
                SocketOption::IpDropMembership {
                    group: multiaddr,
                    iface: interface,
                },
            )
        })
    }

    /// Join an IPv6 multicast group. Index 0 selects the default
    /// multicast route; 1 is loopback and 2 is the shared link.
    /// See [`crate::Net::interfaces`] for host interface identities.
    /// A duplicate join returns `AddrInUse`; an unknown index returns ENODEV.
    pub fn join_multicast_v6(&self, multiaddr: &Ipv6Addr, interface: u32) -> io::Result<()> {
        sys(|k| {
            k.set_option(
                self.fd,
                SocketOption::Ipv6JoinGroup {
                    group: *multiaddr,
                    iface: interface,
                },
            )
        })
    }

    /// Leave a joined group, or return `AddrNotAvailable`. Index 0
    /// removes the most recently joined interface for this group.
    pub fn leave_multicast_v6(&self, multiaddr: &Ipv6Addr, interface: u32) -> io::Result<()> {
        sys(|k| {
            k.set_option(
                self.fd,
                SocketOption::Ipv6LeaveGroup {
                    group: *multiaddr,
                    iface: interface,
                },
            )
        })
    }

    pub fn set_ttl(&self, ttl: u32) -> io::Result<()> {
        let ttl: u8 = ttl
            .try_into()
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        sys(|k| k.set_option(self.fd, SocketOption::IpTtl(ttl)))
    }

    pub fn ttl(&self) -> io::Result<u32> {
        match sys(|k| k.get_option(self.fd, SocketOptionKind::IpTtl))? {
            SocketOption::IpTtl(v) => Ok(v as u32),
            _ => unreachable!(),
        }
    }
}

fn noop_cx() -> Context<'static> {
    Context::from_waker(Waker::noop())
}

fn unwrap_try(p: Poll<io::Result<usize>>) -> io::Result<usize> {
    match p {
        Poll::Ready(r) => r,
        Poll::Pending => Err(io::ErrorKind::WouldBlock.into()),
    }
}

impl Drop for UdpSocket {
    fn drop(&mut self) {
        sys_if_installed(|k| k.close(self.fd));
    }
}

fn inet(addr: Addr) -> SocketAddr {
    match addr {
        Addr::Inet(addr) => addr,
        Addr::Unix(_) => panic!("UdpSocket is Addr::Inet"),
    }
}
