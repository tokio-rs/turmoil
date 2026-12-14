//! TCP state machine.
//!
//! Handshake, streaming data, FIN/RST, half-close, and go-back-N
//! retransmit. Retry timing counts host egress passes; harnesses translate
//! simulated durations into these counts. Adaptive RTO remains a future
//! improvement.
//!
//! ## Go-back-N, not SACK
//!
//! On retransmit we rewind `snd_nxt = snd_una` and re-emit the entire
//! unacked window. Real TCP typically negotiates SACK and resends
//! only the gaps. We don't, for two reasons:
//!
//! - **No reassembly on receive.** Our receiver accepts segments
//!   strictly in order (`seq == rcv_nxt`, else drop). Selective retx
//!   would only pay off if the receiver buffered out-of-order
//!   segments; without that, resending the tail is necessary anyway.
//! - **Simpler state.** No per-segment tracking, no retx queue, no
//!   SACK option parsing.
//!
//! Bytes arrive in order and intact, but recovery timing and packet
//! counts differ from a SACK-capable stack under loss or reordering.
//!
//! # Perf TODO
//! - `segment_all` still sweeps every socket via `SocketTable::iter`
//!   each egress to find ones with transmittable bytes. A dirty-set
//!   (fd pushed whenever send_buf grows or a FIN becomes pending) would
//!   cut that to an O(writers) scan.

use std::io::{Error, ErrorKind, Result};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::task::{Context, Poll};

use bytes::{Bytes, BytesMut};

use crate::kernel::packet::{self, Packet, TcpFlags, TcpSegment, Transport};
use crate::kernel::socket::{Addr, BindKey, Domain, Fd, Socket, Tcb, TcpState, Type};
use crate::kernel::{Kernel, Outbound};

#[derive(Debug)]
pub(super) struct ClosedConnection {
    seq: u32,
    ack: u32,
    expires: u64,
}

/// Drives `Kernel::poll_connect` for `SOCK_STREAM`. First poll builds a
/// TCB in `SynSent`, enqueues the SYN, and parks. Later polls observe
/// the TCB transitioning to `Established` (handshake done) and return
/// `Ready`.
pub(super) fn poll_connect(
    k: &mut Kernel,
    fd: Fd,
    cx: &mut Context<'_>,
    domain: Domain,
    peer: SocketAddr,
    is_bound: bool,
) -> Poll<Result<()>> {
    // Already in flight? Just check state and re-park.
    if let Some(tcb) = &k.lookup(fd).expect("fd validated").tcb {
        return match tcb.state {
            // The handshake can finish and the peer can send FIN before
            // the connect future is polled again. Its response and EOF
            // still belong to a successfully established connection.
            TcpState::Established | TcpState::CloseWait => Poll::Ready(Ok(())),
            TcpState::SynSent | TcpState::SynReceived => {
                park_connect(k, fd, cx);
                Poll::Pending
            }
            // Close mid-connect: SYN retx exhaustion surfaces as
            // TimedOut (Linux's ETIMEDOUT); anything else is the
            // peer RST'ing, which Linux reports as ECONNREFUSED.
            TcpState::Closed
            | TcpState::FinWait1
            | TcpState::FinWait2
            | TcpState::LastAck
            | TcpState::Closing => {
                if tcb.aborted == Some(ErrorKind::TimedOut) {
                    Poll::Ready(Err(Error::from(ErrorKind::TimedOut)))
                } else {
                    Poll::Ready(Err(Error::from(ErrorKind::ConnectionRefused)))
                }
            }
        };
    }

    // First poll: auto-bind if needed, build the TCB, emit SYN.
    if !is_bound {
        auto_bind(k, fd, domain, peer.ip())?;
    }
    let src = local_endpoint(k, fd);
    let isn = initial_sequence(k);
    {
        let st = k.lookup_mut(fd).expect("fd validated");
        st.tcb = Some(Tcb {
            state: TcpState::SynSent,
            peer,
            snd_nxt: isn.wrapping_add(1),
            snd_una: isn.wrapping_add(1),
            snd_wnd: DEFAULT_WINDOW,
            rcv_nxt: 0,
            send_buf: BytesMut::new(),
            recv_buf: BytesMut::new(),
            wr_closed: false,
            peer_fin: false,
            fin_seq: None,
            aborted: None,
            fin_wait2_since: None,
            egress_since_ack: 0,
            retx_attempts: 0,
        });
        st.peer = Some(Addr::Inet(peer));
    }
    k.sockets.insert_connection(src, peer, fd);
    emit(
        k,
        src,
        peer,
        TcpSegment {
            src_port: src.port(),
            dst_port: peer.port(),
            seq: isn,
            ack: 0,
            flags: TcpFlags {
                syn: true,
                ..TcpFlags::default()
            },
            window: DEFAULT_WINDOW,
            payload: Bytes::new(),
        },
    );
    park_connect(k, fd, cx);
    Poll::Pending
}

/// Inbound TCP dispatch.
pub(super) fn deliver(k: &mut Kernel, pkt: &Packet, s: &TcpSegment) {
    let local = SocketAddr::new(pkt.dst, s.dst_port);
    let remote = SocketAddr::new(pkt.src, s.src_port);

    // First try to demux to an established/in-progress connection by
    // 4-tuple. Listener fallback only runs if that misses.
    if let Some(fd) = k.sockets.find_connection(local, remote) {
        handle_on_connection(k, fd, local, remote, s);
        return;
    }

    if s.flags.fin {
        if let Some(closed) = k.closed_connections.get(&(local, remote)) {
            let end = s.seq.wrapping_add(s.payload.len() as u32).wrapping_add(1);
            if end == closed.ack {
                emit_ack(k, local, remote, closed.seq, closed.ack, 0);
                return;
            }
        }
    }

    // Listener fallback — SYN on an otherwise-unknown 4-tuple.
    if s.flags.syn && !s.flags.ack {
        if let Some(listener) = find_listener(k, local) {
            accept_syn(k, listener, local, remote, s);
            return;
        }
        // No listener at this port — reply with RST so the peer sees
        // `ConnectionRefused` instead of timing out.
        emit_rst(k, local, remote, s);
        return;
    }

    // Non-SYN to an unknown 4-tuple. RFC 793 says RST, unless the
    // segment is itself a RST (that would be infinite ping-pong).
    if !s.flags.rst {
        emit_rst(k, local, remote, s);
    }
}

/// Emit a RST in response to `s`. Follows RFC 793's ACK/SEQ rules:
/// if the offending segment carried ACK, reflect `ack` as our `seq`
/// and leave the RST unacked; otherwise set `ack = seq + segment_len`
/// and flag ACK.
fn emit_rst(k: &mut Kernel, local: SocketAddr, remote: SocketAddr, s: &TcpSegment) {
    let (seq, ack, ack_flag) = if s.flags.ack {
        (s.ack, 0, false)
    } else {
        let seg_len = s.payload.len() as u32
            + if s.flags.syn { 1 } else { 0 }
            + if s.flags.fin { 1 } else { 0 };
        (0, s.seq.wrapping_add(seg_len), true)
    };
    emit(
        k,
        local,
        remote,
        TcpSegment {
            src_port: local.port(),
            dst_port: remote.port(),
            seq,
            ack,
            flags: TcpFlags {
                rst: true,
                ack: ack_flag,
                ..TcpFlags::default()
            },
            window: 0,
            payload: Bytes::new(),
        },
    );
}

fn handle_on_connection(
    k: &mut Kernel,
    fd: Fd,
    local: SocketAddr,
    remote: SocketAddr,
    s: &TcpSegment,
) {
    let tcb = k
        .lookup(fd)
        .expect("fd present")
        .tcb
        .as_ref()
        .expect("tcb present");
    let state = tcb.state;
    if s.flags.rst {
        if state == TcpState::SynSent {
            // A delayed refusal from a previous incarnation of this
            // tuple must not abort a new connect.
            if s.flags.ack && s.ack == tcb.snd_nxt {
                abort_connection(k, fd);
            }
        } else if state != TcpState::Closed {
            if s.seq == tcb.rcv_nxt {
                abort_connection(k, fd);
            } else if s.seq.wrapping_sub(tcb.rcv_nxt)
                < u32::from(advertised_window(k.recv_buf_cap, tcb.recv_buf.len()))
            {
                // RFC 5961: challenge an in-window RST that does not
                // identify the next byte exactly. Out-of-window RSTs
                // are ignored.
                emit_ack(
                    k,
                    local,
                    remote,
                    tcb.snd_nxt,
                    tcb.rcv_nxt,
                    advertised_window(k.recv_buf_cap, tcb.recv_buf.len()),
                );
            }
        }
        return;
    }

    match state {
        // Client received SYN-ACK. Move to Established and ACK.
        TcpState::SynSent if s.flags.syn && s.flags.ack => {
            if s.ack != tcb.snd_nxt {
                emit_rst(k, local, remote, s);
                return;
            }
            let recv_cap = k.recv_buf_cap;
            let (snd_nxt, rcv_nxt, window) = {
                let tcb = k.lookup_mut(fd).unwrap().tcb.as_mut().unwrap();
                tcb.state = TcpState::Established;
                tcb.rcv_nxt = s.seq.wrapping_add(1);
                tcb.snd_wnd = s.window;
                (tcb.snd_nxt, tcb.rcv_nxt, advertised_window(recv_cap, 0))
            };
            wake_connect(k, fd);
            emit(
                k,
                local,
                remote,
                TcpSegment {
                    src_port: local.port(),
                    dst_port: remote.port(),
                    seq: snd_nxt,
                    ack: rcv_nxt,
                    flags: TcpFlags {
                        ack: true,
                        ..TcpFlags::default()
                    },
                    window,
                    payload: Bytes::new(),
                },
            );
        }
        // Server received ACK of its SYN-ACK. Promote to Established
        // and push onto the listener's ready queue.
        TcpState::SynReceived if s.flags.ack && !s.flags.syn => {
            let expected_ack = k.lookup(fd).unwrap().tcb.as_ref().unwrap().snd_nxt;
            if s.ack != expected_ack {
                return;
            }
            {
                let tcb = k.lookup_mut(fd).unwrap().tcb.as_mut().unwrap();
                tcb.state = TcpState::Established;
                tcb.snd_wnd = s.window;
            }
            push_to_listener(k, fd, local);
            // The final handshake ACK may also carry data or a FIN,
            // especially when an earlier bare ACK was lost.
            handle_established(k, fd, local, remote, s);
        }
        // Data / ACK / FIN on an open or half-closed connection.
        TcpState::Established
        | TcpState::FinWait1
        | TcpState::FinWait2
        | TcpState::CloseWait
        | TcpState::Closing
        | TcpState::LastAck => handle_established(k, fd, local, remote, s),
        TcpState::Closed => {
            let tcb = k.lookup(fd).unwrap().tcb.as_ref().unwrap();
            let end = s.seq.wrapping_add(s.payload.len() as u32).wrapping_add(1);
            if tcb.aborted.is_none() && s.flags.fin && end == tcb.rcv_nxt {
                emit_ack(k, local, remote, tcb.snd_nxt, tcb.rcv_nxt, 0);
            }
        }
        TcpState::SynSent | TcpState::SynReceived => {
            // Handshake still in progress but segment doesn't match
            // the expected SYN-ACK / ACK. Drop for v1 — RST-on-
            // unexpected is a polish pass.
        }
    }
}

/// ACK processing, in-order data receipt, FIN handling, and waker
/// plumbing. Out-of-order segments are dropped and answered with a
/// duplicate ACK so the sender learns where to resume.
fn handle_established(
    k: &mut Kernel,
    fd: Fd,
    local: SocketAddr,
    remote: SocketAddr,
    s: &TcpSegment,
) {
    // Data for a socket the app already closed has no reader. Linux
    // resets the connection (`tcp_rcv_state_process` on an orphan in
    // FIN_WAIT) so the peer stops sending into the void.
    let st = k.lookup(fd).unwrap();
    let rcv_nxt = st.tcb.as_ref().unwrap().rcv_nxt;
    let end = s.seq.wrapping_add(s.payload.len() as u32);
    if st.fd_closed && !s.payload.is_empty() && seq_gt(end, rcv_nxt) {
        emit_rst(k, local, remote, s);
        abort_connection(k, fd);
        return;
    }

    let mut wake_write = false;
    let mut wake_read = false;
    // Reply to data, FIN, retransmitted SYN-ACKs, and window probes,
    // including segments we cannot accept. This recovers lost ACKs.
    let probe = s.payload.is_empty() && s.seq == rcv_nxt.wrapping_sub(1);
    let send_ack = s.flags.syn || s.flags.fin || !s.payload.is_empty() || probe;
    let recv_cap = k.recv_buf_cap;
    let tick = k.tick;

    {
        let st = k.lookup_mut(fd).unwrap();
        let tcb = st.tcb.as_mut().unwrap();
        // ACK: drain ACK'd bytes from send_buf, refresh advertised
        // window. Wake parked writers only when the ACK advances.
        if s.flags.ack {
            let acked = s.ack.wrapping_sub(tcb.snd_una);
            let in_flight = tcb.snd_nxt.wrapping_sub(tcb.snd_una);
            if acked > 0 && acked <= in_flight {
                // FIN (if sent) sits at `fin_seq` and consumes one seq
                // past the data. Don't try to drain buffer bytes for
                // the FIN's byte.
                let fin_acked = tcb
                    .fin_seq
                    .map(|fs| s.ack == fs.wrapping_add(1))
                    .unwrap_or(false);
                let data_bytes = if fin_acked { acked - 1 } else { acked };
                if data_bytes > 0 {
                    let _ = tcb.send_buf.split_to(data_bytes as usize);
                }
                tcb.snd_una = s.ack;
                // Progress — retx machinery resets.
                tcb.egress_since_ack = 0;
                tcb.retx_attempts = 0;
                wake_write = true;

                // Advance state machine on FIN-ACK.
                if fin_acked {
                    tcb.state = match tcb.state {
                        TcpState::FinWait1 => TcpState::FinWait2,
                        TcpState::Closing => TcpState::Closed,
                        TcpState::LastAck => TcpState::Closed,
                        other => other,
                    };
                    if st.fd_closed && tcb.state == TcpState::FinWait2 {
                        tcb.fin_wait2_since = Some(tick);
                    }
                }
            }
            if tcb.snd_wnd == 0 && s.window > 0 {
                // Persist probes share the idle counter. Newly sent
                // data gets a full retransmission interval.
                tcb.egress_since_ack = 0;
            }
            tcb.snd_wnd = s.window;
        }

        // Data: accept if it lands exactly at rcv_nxt and fits under
        // the receive cap. Gaps, overlaps, and overruns all drop.
        let tcb = st.tcb.as_mut().unwrap();
        if s.seq == tcb.rcv_nxt && !tcb.peer_fin {
            let room = recv_cap.saturating_sub(tcb.recv_buf.len());
            let n = s.payload.len().min(room);
            if n > 0 {
                tcb.recv_buf.extend_from_slice(&s.payload[..n]);
                tcb.rcv_nxt = tcb.rcv_nxt.wrapping_add(n as u32);
                wake_read = true;
            }
        }

        // FIN: consumes one sequence number right after any payload.
        // Accept only if it lands in order.
        let tcb = st.tcb.as_mut().unwrap();
        if s.flags.fin && !tcb.peer_fin {
            let fin_seq = s.seq.wrapping_add(s.payload.len() as u32);
            if fin_seq == tcb.rcv_nxt {
                tcb.peer_fin = true;
                tcb.rcv_nxt = tcb.rcv_nxt.wrapping_add(1);
                // Wake any parked reader so it can observe EOF once
                // the buffer drains.
                wake_read = true;
                let tcb = st.tcb.as_mut().unwrap();
                tcb.state = match tcb.state {
                    TcpState::Established => TcpState::CloseWait,
                    TcpState::FinWait1 => TcpState::Closing,
                    TcpState::FinWait2 => TcpState::Closed,
                    other => other,
                };
            }
        }

        if wake_write {
            st.wake_write();
        }
        if wake_read {
            st.wake_read();
        }
    }

    if send_ack {
        let seq = k.lookup(fd).unwrap().tcb.as_ref().unwrap().snd_nxt;
        emit_ack_at(k, fd, seq);
    }
}

fn accept_syn(
    k: &mut Kernel,
    listener_fd: Fd,
    local: SocketAddr,
    remote: SocketAddr,
    s: &TcpSegment,
) {
    // Check backlog capacity before we allocate anything.
    let (backlog, domain, ty, reuse_addr) = {
        let st = k.lookup(listener_fd).expect("listener present");
        let listen = st.listen.as_ref().expect("listener has ListenState");
        (listen.backlog, st.domain, st.ty, st.reuse_addr)
    };
    // Count in-progress (SynReceived) children + ready children
    // against backlog. Linux separates SYN backlog from accept backlog;
    // we collapse them for v1.
    let in_flight = count_children(k, listener_fd);
    let ready = k
        .lookup(listener_fd)
        .unwrap()
        .listen
        .as_ref()
        .unwrap()
        .ready
        .len();
    if in_flight + ready >= backlog {
        return; // drop — client will perceive as SYN loss
    }

    let child = k.sockets.insert(Socket::new(domain, ty));
    let bind_key = BindKey {
        domain,
        ty,
        local_addr: local.ip(),
        local_port: local.port(),
    };
    // Server child shares the listener's tuple. insert_binding allows
    // multiple fds at one key (REUSEPORT); demux to an accepted child
    // runs by 4-tuple (find_connection) before listener fallback, so
    // this doesn't cross wires.
    k.sockets.insert_binding(bind_key.clone(), child);
    let isn = initial_sequence(k);
    {
        let st = k.sockets.get_mut(child).unwrap();
        st.parent_listener = Some(listener_fd);
        st.reuse_addr = reuse_addr;
        st.bound = Some(bind_key);
        st.peer = Some(Addr::Inet(remote));
        st.tcb = Some(Tcb {
            state: TcpState::SynReceived,
            peer: remote,
            snd_nxt: isn.wrapping_add(1),
            snd_una: isn.wrapping_add(1),
            snd_wnd: s.window,
            rcv_nxt: s.seq.wrapping_add(1),
            send_buf: BytesMut::new(),
            recv_buf: BytesMut::new(),
            wr_closed: false,
            peer_fin: false,
            fin_seq: None,
            aborted: None,
            fin_wait2_since: None,
            egress_since_ack: 0,
            retx_attempts: 0,
        });
    }
    k.sockets.insert_connection(local, remote, child);
    emit(
        k,
        local,
        remote,
        TcpSegment {
            src_port: local.port(),
            dst_port: remote.port(),
            seq: isn,
            ack: s.seq.wrapping_add(1),
            flags: TcpFlags {
                syn: true,
                ack: true,
                ..TcpFlags::default()
            },
            window: DEFAULT_WINDOW,
            payload: Bytes::new(),
        },
    );
}

fn push_to_listener(k: &mut Kernel, child: Fd, local: SocketAddr) {
    // The listener shares `local` with the child. Find it.
    let Some(listener_fd) = find_listener(k, local) else {
        return;
    };
    let wakers: Vec<_> = {
        let listen = k
            .lookup_mut(listener_fd)
            .unwrap()
            .listen
            .as_mut()
            .expect("listener");
        listen.ready.push_back(child);
        std::mem::take(&mut listen.accept_wakers)
    };
    for w in wakers {
        w.wake();
    }
}

fn park_connect(k: &mut Kernel, fd: Fd, cx: &mut Context<'_>) {
    let st = k.lookup_mut(fd).expect("fd present");
    st.connect_waker = Some(cx.waker().clone());
}

fn wake_connect(k: &mut Kernel, fd: Fd) {
    if let Some(w) = k.lookup_mut(fd).unwrap().connect_waker.take() {
        w.wake();
    }
}

/// Decide how to close a TCP socket being dropped by the shim. Returns
/// `true` if the caller should reap the table entry immediately; `false`
/// means "leave the entry alive so the kernel can keep draining queued
/// bytes / FIN / ACKs, reap later via `reap_closed`".
///
/// RST-worthy cases (unread bytes)
/// get an immediate RST and are reaped here. Clean drops on a
/// still-active connection queue FIN (if not already) and leave the
/// TCB alive through its close states. Non-TCP / listener / already
/// terminal sockets are reaped immediately.
pub(super) fn on_close(k: &mut Kernel, fd: Fd) -> bool {
    enum Action {
        Reap,
        Linger,
        Rst {
            local: SocketAddr,
            remote: SocketAddr,
        },
        CloseListener,
    }

    let action = {
        let Some(st) = k.sockets.get(fd) else {
            return true;
        };
        match (st.ty, st.tcb.as_ref(), st.listen.as_ref()) {
            (Type::Stream, None, Some(_)) => {
                // Listener being closed — RST any unaccepted children
                // (both accept-ready and still-handshaking) before
                // reaping the listener itself.
                Action::CloseListener
            }
            (Type::Stream, Some(tcb), _)
                if tcb.aborted.is_none()
                    && tcb.state != TcpState::Closed
                    && tcb.state != TcpState::SynSent
                    && tcb.state != TcpState::SynReceived =>
            {
                if !tcb.recv_buf.is_empty() {
                    // Unread bytes on drop → RST (Linux behavior).
                    Action::Rst {
                        local: bound_endpoint(st),
                        remote: tcb.peer,
                    }
                } else {
                    // Clean drop: let TCP finish closing in the
                    // background. Our helper path below queues FIN if
                    // the app never called shutdown.
                    Action::Linger
                }
            }
            _ => Action::Reap,
        }
    };

    match action {
        Action::Reap => {
            remember_closed(k, fd);
            true
        }
        Action::Rst { local, remote } => {
            // Writes and shutdown queue bytes/FIN until the next egress.
            // Send what the peer's window permits before the reset, so a
            // write followed by an immediate close does not lose its reply.
            // An abortive close still discards anything beyond that window.
            segment_one(k, fd);
            let (seq, ack) = {
                let tcb = k.lookup(fd).unwrap().tcb.as_ref().unwrap();
                (tcb.snd_nxt, tcb.rcv_nxt)
            };
            emit(
                k,
                local,
                remote,
                TcpSegment {
                    src_port: local.port(),
                    dst_port: remote.port(),
                    seq,
                    ack,
                    flags: TcpFlags {
                        rst: true,
                        ack: true,
                        ..TcpFlags::default()
                    },
                    window: 0,
                    payload: Bytes::new(),
                },
            );
            true
        }
        Action::Linger => {
            // Mark the socket as fd-closed and, if the app hasn't
            // shut the write side yet, queue a FIN. The TCB stays in
            // the table so egress / deliver can finish the close
            // handshake. `reap_closed` reaps once TCP reaches a
            // terminal state.
            let st = k.sockets.get_mut(fd).unwrap();
            st.fd_closed = true;
            let tcb = st.tcb.as_mut().unwrap();
            if tcb.state == TcpState::FinWait2 {
                tcb.fin_wait2_since = Some(k.tick);
            }
            if !tcb.wr_closed {
                let fin_seq = tcb.snd_una.wrapping_add(tcb.send_buf.len() as u32);
                tcb.fin_seq = Some(fin_seq);
                tcb.wr_closed = true;
                tcb.state = match tcb.state {
                    TcpState::Established => TcpState::FinWait1,
                    TcpState::CloseWait => TcpState::LastAck,
                    other => other,
                };
            }
            false
        }
        Action::CloseListener => {
            // Collect every unaccepted child and RST each. Real Linux
            // does this synchronously on listener destroy.
            //
            // Unaccepted = sitting in `listen.ready` (established but
            // not yet handed to the app) OR still handshaking in
            // SynReceived. Accepted children own their own lifecycle
            // via the user's TcpStream.
            let children: Vec<Fd> = k
                .sockets
                .iter()
                .filter(|(_, st)| st.parent_listener == Some(fd))
                .map(|(child, _)| child)
                .collect();
            for child in children {
                let Some(st) = k.sockets.get(child) else {
                    continue;
                };
                let Some(tcb) = st.tcb.as_ref() else {
                    k.sockets.remove(child);
                    continue;
                };
                let child_local = bound_endpoint(st);
                let (seq, ack, peer) = (tcb.snd_nxt, tcb.rcv_nxt, tcb.peer);
                emit(
                    k,
                    child_local,
                    peer,
                    TcpSegment {
                        src_port: child_local.port(),
                        dst_port: peer.port(),
                        seq,
                        ack,
                        flags: TcpFlags {
                            rst: true,
                            ack: true,
                            ..TcpFlags::default()
                        },
                        window: 0,
                        payload: Bytes::new(),
                    },
                );
                k.sockets.remove(child);
            }
            true
        }
    }
}

/// Reap any sockets the shim has dropped that have now reached a
/// terminal TCP state. Called at the end of each `egress` pass.
pub(super) fn reap_closed(k: &mut Kernel) {
    let victims: Vec<Fd> = k
        .sockets
        .iter()
        .filter(|(_, s)| {
            s.fd_closed
                && s.tcb
                    .as_ref()
                    .map(|t| {
                        t.state == TcpState::Closed
                            || (t.state == TcpState::FinWait2
                                && t.fin_wait2_since.is_some_and(|since| {
                                    k.tick.saturating_sub(since) >= u64::from(k.fin_wait2_timeout)
                                }))
                    })
                    .unwrap_or(true)
        })
        .map(|(fd, _)| fd)
        .collect();
    for fd in victims {
        remember_closed(k, fd);
        k.sockets.remove(fd);
    }
}

fn remember_closed(k: &mut Kernel, fd: Fd) {
    let Some(st) = k.sockets.get(fd) else { return };
    let Some(tcb) = &st.tcb else { return };
    if tcb.state != TcpState::Closed || tcb.aborted.is_some() || !tcb.peer_fin {
        return;
    }
    let pair = (bound_endpoint(st), tcb.peer);
    let expires = k.tick.saturating_add(u64::from(k.time_wait_timeout));
    k.closed_connections.insert(
        pair,
        ClosedConnection {
            seq: tcb.snd_nxt,
            ack: tcb.rcv_nxt,
            expires,
        },
    );
    k.closed_expirations.push_back((expires, pair));
}

pub(super) fn expire_closed(k: &mut Kernel) {
    while k
        .closed_expirations
        .front()
        .is_some_and(|(at, _)| *at <= k.tick)
    {
        let (at, pair) = k.closed_expirations.pop_front().unwrap();
        if k.closed_connections
            .get(&pair)
            .is_some_and(|closed| closed.expires == at)
        {
            k.closed_connections.shift_remove(&pair);
        }
    }
}

fn emit_ack(
    k: &mut Kernel,
    local: SocketAddr,
    remote: SocketAddr,
    seq: u32,
    ack: u32,
    window: u16,
) {
    emit(
        k,
        local,
        remote,
        TcpSegment {
            src_port: local.port(),
            dst_port: remote.port(),
            seq,
            ack,
            flags: TcpFlags {
                ack: true,
                ..TcpFlags::default()
            },
            window,
            payload: Bytes::new(),
        },
    );
}

/// Mark a connection as aborted and wake parked tasks. Bytes that
/// arrived before the reset stay readable, as with Linux; after a
/// peer FIN, reads then see EOF rather than the error.
fn abort_connection(k: &mut Kernel, fd: Fd) {
    let tcb = k.lookup(fd).unwrap().tcb.as_ref().unwrap();
    let error = if tcb.state == TcpState::CloseWait {
        ErrorKind::BrokenPipe
    } else {
        ErrorKind::ConnectionReset
    };
    abort_with(k, fd, error);
}

/// Abort via retransmit exhaustion. Same flush/wake as
/// [`abort_connection`] but surfaces as `TimedOut` rather than
/// `ConnectionReset`, matching Linux's `ETIMEDOUT` from
/// `tcp_retries2`. No RST is emitted — exhaustion means packets
/// weren't reaching the peer, so another RST would fare no better.
fn abort_timed_out(k: &mut Kernel, fd: Fd) {
    abort_with(k, fd, ErrorKind::TimedOut);
}

/// Returns the post-abort error a syscall should surface, if any.
fn abort_error(tcb: &Tcb) -> Option<Error> {
    tcb.aborted.map(Error::from)
}

fn abort_with(k: &mut Kernel, fd: Fd, error: ErrorKind) {
    let st = k.lookup_mut(fd).unwrap();
    if let Some(tcb) = st.tcb.as_mut() {
        tcb.aborted = Some(error);
        tcb.state = TcpState::Closed;
        tcb.send_buf.clear();
    }
    if let Some(w) = st.connect_waker.take() {
        w.wake();
    }
    st.wake_read();
    st.wake_write();
    if let Some(parent) = st.parent_listener {
        if let Some(listen) = k.sockets.get_mut(parent).and_then(|s| s.listen.as_mut()) {
            listen.ready.retain(|&child| child != fd);
        }
        k.sockets.remove(fd);
    }
}

/// Find a listening socket bound to `local` (or the matching wildcard).
fn find_listener(k: &Kernel, local: SocketAddr) -> Option<Fd> {
    let domain = match local {
        SocketAddr::V4(_) => Domain::Inet,
        SocketAddr::V6(_) => Domain::Inet6,
    };
    let exact = BindKey {
        domain,
        ty: Type::Stream,
        local_addr: local.ip(),
        local_port: local.port(),
    };
    let wildcard_ip = match local {
        SocketAddr::V4(_) => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        SocketAddr::V6(_) => IpAddr::V6(Ipv6Addr::UNSPECIFIED),
    };
    let wildcard = BindKey {
        domain,
        ty: Type::Stream,
        local_addr: wildcard_ip,
        local_port: local.port(),
    };
    for key in [&exact, &wildcard] {
        for &fd in k.sockets.find_by_bind(key) {
            if k.sockets.get(fd).unwrap().listen.is_some() {
                return Some(fd);
            }
        }
    }
    None
}

/// Count child sockets owned by `listener_fd`'s tuple that are still
/// handshaking (`SynReceived`). Charged against the listener's backlog
/// alongside the accept-ready queue.
fn count_children(k: &Kernel, listener_fd: Fd) -> usize {
    k.sockets
        .iter()
        .filter(|(_, st)| {
            st.parent_listener == Some(listener_fd)
                && st
                    .tcb
                    .as_ref()
                    .is_some_and(|t| t.state == TcpState::SynReceived)
        })
        .count()
}

fn emit(k: &mut Kernel, src: SocketAddr, dst: SocketAddr, seg: TcpSegment) {
    k.outbound.push_back(Outbound::Network(Packet {
        src: src.ip(),
        dst: dst.ip(),
        ttl: 64,
        payload: Transport::Tcp(seg),
    }));
}

fn local_endpoint(k: &Kernel, fd: Fd) -> SocketAddr {
    let bind = k
        .lookup(fd)
        .unwrap()
        .bound
        .as_ref()
        .expect("fd bound by now");
    let ip = if bind.local_addr.is_unspecified() {
        // Pick a concrete source IP. For loopback peers the shim-side
        // bind uses 127.0.0.1/::1 already; wildcard binds only arise
        // from `0.0.0.0:0`. Match against the TCB peer.
        let peer = k.lookup(fd).unwrap().tcb.as_ref().map(|t| t.peer.ip());
        match peer {
            Some(p) if p.is_loopback() => match p {
                IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
                IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
            },
            Some(p) => k
                .interfaces
                .get(super::InterfaceId::Link)
                .addresses
                .iter()
                .copied()
                .find(|a| a.is_ipv4() == p.is_ipv4())
                .unwrap_or(bind.local_addr),
            None => bind.local_addr,
        }
    } else {
        bind.local_addr
    };
    SocketAddr::new(ip, bind.local_port)
}

fn auto_bind(k: &mut Kernel, fd: Fd, domain: Domain, dst: IpAddr) -> Result<()> {
    let local_ip = if dst.is_loopback() {
        match dst {
            IpAddr::V4(_) => IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V6(_) => IpAddr::V6(Ipv6Addr::LOCALHOST),
        }
    } else {
        k.interfaces
            .get(super::InterfaceId::Link)
            .addresses
            .iter()
            .copied()
            .find(|a| a.is_ipv4() == dst.is_ipv4())
            .ok_or_else(|| Error::from(ErrorKind::AddrNotAvailable))?
    };
    let port = k
        .sockets
        .allocate_port(domain, Type::Stream)
        .ok_or_else(|| Error::from(ErrorKind::AddrInUse))?;
    let key = BindKey {
        domain,
        ty: Type::Stream,
        local_addr: local_ip,
        local_port: port,
    };
    k.sockets.insert_binding(key.clone(), fd);
    k.sockets.get_mut(fd).expect("fd present").bound = Some(key);
    Ok(())
}

fn initial_sequence(k: &mut Kernel) -> u32 {
    let v = k.tcp_isn;
    // Deterministic bump — real kernels randomize, but we want
    // reproducibility. Large step to keep successive connections'
    // sequence spaces from colliding visually.
    k.tcp_isn = k.tcp_isn.wrapping_add(0x1_0000);
    v
}

enum ReadState {
    Data,
    Eof,
    WouldBlock,
    Failed(Error),
}

/// Bytes that arrived before a reset are read first, then EOF if the
/// peer finished sending, as Linux checks `SOCK_DONE` before `sk_err`.
fn read_state(tcb: &Tcb) -> ReadState {
    if !tcb.recv_buf.is_empty() {
        ReadState::Data
    } else if tcb.peer_fin {
        ReadState::Eof
    } else if let Some(error) = abort_error(tcb) {
        ReadState::Failed(error)
    } else if matches!(
        tcb.state,
        TcpState::Established | TcpState::FinWait1 | TcpState::FinWait2 | TcpState::CloseWait
    ) {
        ReadState::WouldBlock
    } else {
        ReadState::Failed(ErrorKind::NotConnected.into())
    }
}

enum WriteState {
    Space(usize),
    WouldBlock,
    Failed(Error),
}

fn write_state(tcb: &Tcb, send_cap: usize) -> WriteState {
    if let Some(error) = abort_error(tcb) {
        return WriteState::Failed(error);
    }
    if tcb.wr_closed {
        return WriteState::Failed(ErrorKind::BrokenPipe.into());
    }
    if !matches!(tcb.state, TcpState::Established | TcpState::CloseWait) {
        return WriteState::Failed(ErrorKind::NotConnected.into());
    }
    match send_cap.saturating_sub(tcb.send_buf.len()) {
        0 => WriteState::WouldBlock,
        space => WriteState::Space(space),
    }
}

/// Copy bytes into the socket's `send_buf`, up to the remaining
/// capacity. Returns `Pending` (parking write-side waker) when the buffer
/// is already full. Segmentation and the actual wire emit happen later,
/// in `segment_all` during `egress`.
pub(super) fn poll_send(
    k: &mut Kernel,
    fd: Fd,
    cx: &mut Context<'_>,
    buf: &[u8],
) -> Poll<Result<usize>> {
    let send_cap = k.send_buf_cap;
    let st = match k.lookup_mut(fd) {
        Ok(st) => st,
        Err(e) => return Poll::Ready(Err(e)),
    };
    let Some(tcb) = st.tcb.as_ref() else {
        return Poll::Ready(Err(Error::from(ErrorKind::NotConnected)));
    };
    let space = match write_state(tcb, send_cap) {
        WriteState::Failed(error) => return Poll::Ready(Err(error)),
        // An empty write needs no buffer space, so it never waits.
        _ if buf.is_empty() => return Poll::Ready(Ok(0)),
        WriteState::WouldBlock => {
            st.register_write_waker(cx.waker());
            return Poll::Pending;
        }
        WriteState::Space(space) => space,
    };
    let n = buf.len().min(space);
    st.tcb
        .as_mut()
        .unwrap()
        .send_buf
        .extend_from_slice(&buf[..n]);
    Poll::Ready(Ok(n))
}

/// Close the write side. Queues a FIN to ride out after any buffered
/// data drains; state advances on FIN-ACK. Idempotent on an already-
/// shut side.
pub(super) fn poll_shutdown_write(
    k: &mut Kernel,
    fd: Fd,
    _cx: &mut Context<'_>,
) -> Poll<Result<()>> {
    let st = match k.lookup_mut(fd) {
        Ok(st) => st,
        Err(e) => return Poll::Ready(Err(e)),
    };
    let Some(tcb) = st.tcb.as_mut() else {
        return Poll::Ready(Err(Error::from(ErrorKind::NotConnected)));
    };
    if !tcb.peer_fin {
        if let Some(e) = abort_error(tcb) {
            return Poll::Ready(Err(e));
        }
    }
    if tcb.wr_closed {
        return Poll::Ready(Ok(()));
    }
    // FIN rides out after any queued bytes — its seq sits right past
    // the last byte the app accepted into send_buf.
    let fin_seq = tcb.snd_una.wrapping_add(tcb.send_buf.len() as u32);
    tcb.fin_seq = Some(fin_seq);
    tcb.wr_closed = true;
    tcb.state = match tcb.state {
        TcpState::Established => TcpState::FinWait1,
        TcpState::CloseWait => TcpState::LastAck,
        other => other,
    };
    // Writes now fail immediately, even if the send buffer is still full.
    // Wake readiness waiters so they can observe that transition.
    st.wake_write();
    Poll::Ready(Ok(()))
}

/// Drain bytes from the socket's `recv_buf` into `buf`. Returns
/// `Pending` (parking read-side waker) when the buffer is empty. An ACK
/// is emitted afterward if the drain opened enough window to be worth
/// advertising — avoids silly-window syndrome on tiny reads.
pub(super) fn poll_recv(
    k: &mut Kernel,
    fd: Fd,
    cx: &mut Context<'_>,
    buf: &mut [u8],
) -> Poll<Result<usize>> {
    poll_recv_vectored(k, fd, Some(cx), &mut [std::io::IoSliceMut::new(buf)])
}

pub(super) fn poll_recv_vectored(
    k: &mut Kernel,
    fd: Fd,
    cx: Option<&mut Context<'_>>,
    bufs: &mut [std::io::IoSliceMut<'_>],
) -> Poll<Result<usize>> {
    let recv_cap = k.recv_buf_cap;
    let (n, window_before, window_after, peer_fin, local) = {
        let st = match k.lookup_mut(fd) {
            Ok(st) => st,
            Err(e) => return Poll::Ready(Err(e)),
        };
        let Some(tcb) = st.tcb.as_ref() else {
            return Poll::Ready(Err(Error::from(ErrorKind::NotConnected)));
        };
        match read_state(tcb) {
            ReadState::Data => {}
            ReadState::Eof => return Poll::Ready(Ok(0)),
            ReadState::Failed(error) => return Poll::Ready(Err(error)),
            ReadState::WouldBlock => {
                if let Some(cx) = cx {
                    st.register_read_waker(cx.waker());
                }
                return Poll::Pending;
            }
        }
        let local = bound_endpoint(st);
        let tcb = st.tcb.as_mut().unwrap();
        let window_before = recv_cap.saturating_sub(tcb.recv_buf.len());
        let mut n = 0;
        for buf in bufs {
            let len = tcb.recv_buf.len().min(buf.len());
            let drained = tcb.recv_buf.split_to(len);
            buf[..len].copy_from_slice(&drained);
            n += len;
            if tcb.recv_buf.is_empty() {
                break;
            }
        }
        // Window-update trigger: advertise once the window reopens to a
        // useful size, or when we freed ≥ half the recv cap. Without the
        // first rule a peer stalled on a (nearly) zero window waits
        // forever when the app drains in small reads.
        let window_after = recv_cap.saturating_sub(tcb.recv_buf.len());
        (n, window_before, window_after, tcb.peer_fin, local)
    };
    let useful = (recv_cap / 2).min(mss_for(k, local.ip())).max(1);
    let should_update_window = !peer_fin
        && n > 0
        && (n >= recv_cap / 2 || (window_before < useful && window_after >= useful));

    if should_update_window {
        let seq = k.lookup(fd).unwrap().tcb.as_ref().unwrap().snd_nxt;
        emit_ack_at(k, fd, seq);
    }

    Poll::Ready(Ok(n))
}

/// Like [`poll_read`] but leaves `recv_buf` intact. No window update
/// is emitted — we haven't actually freed any buffer space.
pub(super) fn poll_peek(
    k: &mut Kernel,
    fd: Fd,
    cx: &mut Context<'_>,
    buf: &mut [u8],
) -> Poll<Result<usize>> {
    let st = match k.lookup_mut(fd) {
        Ok(st) => st,
        Err(e) => return Poll::Ready(Err(e)),
    };
    let Some(tcb) = st.tcb.as_ref() else {
        return Poll::Ready(Err(Error::from(ErrorKind::NotConnected)));
    };
    match read_state(tcb) {
        ReadState::Data => {}
        ReadState::Eof => return Poll::Ready(Ok(0)),
        ReadState::Failed(error) => return Poll::Ready(Err(error)),
        ReadState::WouldBlock => {
            st.register_read_waker(cx.waker());
            return Poll::Pending;
        }
    }
    let n = tcb.recv_buf.len().min(buf.len());
    buf[..n].copy_from_slice(&tcb.recv_buf[..n]);
    Poll::Ready(Ok(n))
}

/// Mirrors `tcp_poll`: an abort sets every flag; a FIN closes the read
/// side; `write_closed` needs both directions shut, like `EPOLLHUP`.
pub(super) fn readiness(st: &Socket, send_cap: usize) -> super::Readiness {
    let tcb = st.tcb.as_ref().expect("connected stream has tcb");
    let closed = tcb.state == TcpState::Closed;
    let read_closed = tcb.peer_fin || closed;
    let write_closed = closed || (tcb.wr_closed && tcb.peer_fin);
    super::Readiness {
        readable: !matches!(read_state(tcb), ReadState::WouldBlock),
        writable: !matches!(write_state(tcb, send_cap), WriteState::WouldBlock),
        read_closed,
        write_closed,
        error: tcb.aborted.is_some(),
    }
}

/// Count-based retransmit sweep. For each TCB with unacked data,
/// increment the "egress passes since ACK progress" counter. Once it
/// crosses `retx_threshold`, rewind `snd_nxt = snd_una` so the next
/// `segment_all` pass re-emits from the oldest unacked byte
/// (go-back-N — see the module-level doc for why we don't do SACK).
/// After `retx_max` attempts, abort with `TimedOut`.
///
/// Count-based (not time-based) so the mechanism is harness-agnostic:
/// harnesses with fixed-width ticks translate N ticks to sim time,
/// interleaving harnesses see it as a quantum count. Tests care about
/// "dropped packet → retx eventually happens," not exact timing.
pub(super) fn check_retx(k: &mut Kernel) {
    let threshold = k.retx_threshold;
    let max = k.retx_max;
    let candidates: Vec<Fd> = k
        .sockets
        .iter()
        .filter_map(|(fd, st)| {
            let tcb = st.tcb.as_ref()?;
            // Handshake states have implicit in-flight (the SYN or
            // SYN-ACK). Data states use snd_una != snd_nxt.
            let handshake = matches!(tcb.state, TcpState::SynSent | TcpState::SynReceived);
            let data = tcb.state.sends() && tcb.snd_una != tcb.snd_nxt;
            if handshake || data {
                Some(fd)
            } else {
                None
            }
        })
        .collect();

    let mut abort: Vec<Fd> = Vec::new();
    let mut resend_handshake: Vec<Fd> = Vec::new();
    for fd in candidates {
        let tcb = k.sockets.get_mut(fd).unwrap().tcb.as_mut().unwrap();
        tcb.egress_since_ack += 1;
        if tcb.egress_since_ack < threshold {
            continue;
        }
        if tcb.retx_attempts >= max {
            abort.push(fd);
            continue;
        }
        tcb.retx_attempts += 1;
        tcb.egress_since_ack = 0;
        match tcb.state {
            TcpState::SynSent | TcpState::SynReceived => resend_handshake.push(fd),
            _ => {
                // Rewind to oldest unacked byte. `segment_all` below
                // will re-chop from snd_una; any in-flight tail gets
                // re-sent too (go-back-N) — wasteful but correct
                // without an out-of-order receive queue on the peer
                // side.
                tcb.snd_nxt = tcb.snd_una;
            }
        }
    }
    for fd in resend_handshake {
        emit_handshake(k, fd);
    }
    for fd in abort {
        abort_timed_out(k, fd);
    }
    probe_zero_windows(k, threshold);
}

/// Persist timer. A sender stalled on a zero window relies on the
/// peer's window update, which can be lost. Every `threshold` egress
/// passes, send a probe (`seq = snd_una - 1`) that the peer answers
/// with an ACK carrying its current window. Unlike retransmits, probes
/// never abort the connection — Linux keeps probing a live peer.
fn probe_zero_windows(k: &mut Kernel, threshold: u32) {
    let stalled: Vec<Fd> = k
        .sockets
        .iter()
        .filter(|(_, st)| st.tcb.as_ref().is_some_and(Tcb::needs_window_probe))
        .map(|(fd, _)| fd)
        .collect();
    for fd in stalled {
        let tcb = k.sockets.get_mut(fd).unwrap().tcb.as_mut().unwrap();
        tcb.egress_since_ack += 1;
        if tcb.egress_since_ack < threshold {
            continue;
        }
        tcb.egress_since_ack = 0;
        let seq = tcb.snd_una.wrapping_sub(1);
        emit_ack_at(k, fd, seq);
    }
}

fn emit_ack_at(k: &mut Kernel, fd: Fd, seq: u32) {
    let st = k.lookup(fd).unwrap();
    let local = bound_endpoint(st);
    let tcb = st.tcb.as_ref().unwrap();
    let remote = tcb.peer;
    let segment = TcpSegment {
        src_port: local.port(),
        dst_port: remote.port(),
        seq,
        ack: tcb.rcv_nxt,
        flags: TcpFlags {
            ack: true,
            ..TcpFlags::default()
        },
        window: advertised_window(k.recv_buf_cap, tcb.recv_buf.len()),
        payload: Bytes::new(),
    };
    emit(k, local, remote, segment);
}

/// Re-emit the SYN (client, `SynSent`) or SYN-ACK (server,
/// `SynReceived`) for a handshake that's been stuck. Reuses
/// `snd_una - 1` as the seq — matches the ISN used at initial emit,
/// since `snd_una` was set to `isn + 1` there.
fn emit_handshake(k: &mut Kernel, fd: Fd) {
    let st = k.lookup(fd).expect("retx candidate");
    let tcb = st.tcb.as_ref().expect("handshake state has tcb");
    let local = bound_endpoint(st);
    let remote = tcb.peer;
    let seq = tcb.snd_una.wrapping_sub(1);
    let (ack_flag, ack) = match tcb.state {
        TcpState::SynSent => (false, 0),
        TcpState::SynReceived => (true, tcb.rcv_nxt),
        _ => unreachable!("emit_handshake only called for SynSent/SynReceived"),
    };
    emit(
        k,
        local,
        remote,
        TcpSegment {
            src_port: local.port(),
            dst_port: remote.port(),
            seq,
            ack,
            flags: TcpFlags {
                syn: true,
                ack: ack_flag,
                ..TcpFlags::default()
            },
            window: DEFAULT_WINDOW,
            payload: Bytes::new(),
        },
    );
}

/// Sweep all TCP sockets with transmittable bytes or a pending FIN
/// and chop them into MSS-sized segments bounded by the peer's
/// advertised window. Invoked by `egress` before the outbound drain,
/// so newly-segmented packets ride the same pump that handles UDP and
/// handshake traffic.
pub(super) fn segment_all(k: &mut Kernel) {
    let candidates: Vec<Fd> = k
        .sockets
        .iter()
        .filter(|(_, s)| {
            s.tcb
                .as_ref()
                .map(|t| {
                    let has_data = t.send_buf.len() > (t.snd_nxt.wrapping_sub(t.snd_una)) as usize;
                    t.state.sends() && (has_data || t.fin_pending())
                })
                .unwrap_or(false)
        })
        .map(|(fd, _)| fd)
        .collect();

    for fd in candidates {
        segment_one(k, fd);
    }
}

fn segment_one(k: &mut Kernel, fd: Fd) {
    let local = {
        let st = k.lookup(fd).unwrap();
        bound_endpoint(st)
    };
    let mss = mss_for(k, local.ip());
    let recv_cap = k.recv_buf_cap;

    loop {
        let (seq, payload, is_fin) = {
            let tcb = k.lookup_mut(fd).unwrap().tcb.as_mut().unwrap();
            let in_flight = tcb.snd_nxt.wrapping_sub(tcb.snd_una) as usize;
            let unsent = tcb.send_buf.len().saturating_sub(in_flight);
            let wnd_remaining = (tcb.snd_wnd as usize).saturating_sub(in_flight);
            let fin_pending = tcb.fin_pending();

            if unsent > 0 && wnd_remaining > 0 {
                let n = unsent.min(mss).min(wnd_remaining);
                let start = in_flight;
                let end = start + n;
                let payload = Bytes::copy_from_slice(&tcb.send_buf[start..end]);
                let seq = tcb.snd_nxt;
                tcb.snd_nxt = tcb.snd_nxt.wrapping_add(n as u32);
                (seq, payload, false)
            } else if fin_pending && wnd_remaining > 0 {
                // Emit the FIN. It occupies one sequence number but
                // carries no payload.
                let seq = tcb.snd_nxt;
                tcb.snd_nxt = tcb.snd_nxt.wrapping_add(1);
                (seq, Bytes::new(), true)
            } else {
                return;
            }
        };
        let remote = k.lookup(fd).unwrap().tcb.as_ref().unwrap().peer;
        let (rcv_nxt, window) = {
            let tcb = k.lookup(fd).unwrap().tcb.as_ref().unwrap();
            (tcb.rcv_nxt, advertised_window(recv_cap, tcb.recv_buf.len()))
        };
        emit(
            k,
            local,
            remote,
            TcpSegment {
                src_port: local.port(),
                dst_port: remote.port(),
                seq,
                ack: rcv_nxt,
                flags: TcpFlags {
                    ack: true,
                    psh: !is_fin && !payload.is_empty(),
                    fin: is_fin,
                    ..TcpFlags::default()
                },
                window,
                payload,
            },
        );
    }
}

/// Maximum TCP payload for a segment leaving `src_ip`. Mirrors the UDP
/// MTU math: pick the right MTU (loopback vs. external), subtract IP +
/// TCP headers.
fn mss_for(k: &Kernel, src_ip: IpAddr) -> usize {
    let ip_hdr = match src_ip {
        IpAddr::V4(_) => packet::IPV4_HEADER_SIZE as u32,
        IpAddr::V6(_) => packet::IPV6_HEADER_SIZE as u32,
    };
    let mtu = if src_ip.is_loopback() {
        k.interfaces.get(super::InterfaceId::Loopback).mtu
    } else {
        k.interfaces.get(super::InterfaceId::Link).mtu
    };
    mtu.saturating_sub(ip_hdr)
        .saturating_sub(packet::TCP_HEADER_SIZE as u32) as usize
}

/// Pull the local endpoint for an established socket — wildcard binds
/// never reach here (the handshake path concretizes the source IP
/// before inserting into the TCB).
fn bound_endpoint(st: &Socket) -> SocketAddr {
    let bind = st.bound.as_ref().expect("bound at handshake time");
    SocketAddr::new(bind.local_addr, bind.local_port)
}

/// `a > b` in sequence space (RFC 1982 serial arithmetic).
fn seq_gt(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

fn advertised_window(recv_buf_cap: usize, recv_buf_len: usize) -> u16 {
    recv_buf_cap
        .saturating_sub(recv_buf_len)
        .min(u16::MAX as usize) as u16
}

const DEFAULT_WINDOW: u16 = 65535;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::KernelConfig;
    use std::task::Waker;
    use tokio_test::{assert_pending, assert_ready_ok, task};

    /// Complete a handshake with a peer whose packets the test controls.
    fn connected(cfg: KernelConfig) -> (Kernel, Fd, Packet) {
        let mut kernel = Kernel::with_config(cfg);
        kernel.add_address("192.0.2.1".parse().unwrap());
        let peer = "192.0.2.2:9000".parse().unwrap();
        let fd = kernel.open(Domain::Inet, Type::Stream);
        let cx = &mut Context::from_waker(Waker::noop());
        assert_pending!(kernel.poll_connect(fd, cx, &Addr::Inet(peer)));
        let mut packets = Vec::new();
        kernel.egress(&mut packets);
        let syn = packets.pop().unwrap();
        let Transport::Tcp(syn) = syn.payload else {
            panic!("expected SYN");
        };
        let mut reply = Packet {
            src: peer.ip(),
            dst: "192.0.2.1".parse().unwrap(),
            ttl: 64,
            payload: Transport::Tcp(TcpSegment {
                src_port: syn.dst_port,
                dst_port: syn.src_port,
                seq: 100,
                ack: syn.seq.wrapping_add(1),
                flags: TcpFlags {
                    syn: true,
                    ack: true,
                    ..TcpFlags::default()
                },
                window: 1,
                payload: Bytes::new(),
            }),
        };
        kernel.deliver(reply.clone());
        assert_ready_ok!(kernel.poll_connect(fd, cx, &Addr::Inet(peer)));
        kernel.egress(&mut packets);
        let Transport::Tcp(segment) = &mut reply.payload else {
            unreachable!();
        };
        segment.seq += 1;
        segment.flags.syn = false;
        (kernel, fd, reply)
    }

    #[test]
    fn abortive_close_sends_only_what_fits_before_reset() {
        for window in [0, 1, 5, 6] {
            let (mut kernel, fd, mut reply) = connected(KernelConfig::default());
            let Transport::Tcp(segment) = &mut reply.payload else {
                unreachable!();
            };
            segment.window = window;
            segment.payload = Bytes::from_static(b"unread");
            kernel.deliver(reply);
            let cx = &mut Context::from_waker(Waker::noop());
            assert_eq!(assert_ready_ok!(kernel.poll_send(fd, cx, b"reply")), 5);
            assert_ready_ok!(kernel.poll_shutdown_write(fd, cx));
            let seq = kernel.lookup(fd).unwrap().tcb.as_ref().unwrap().snd_nxt;

            kernel.close(fd);
            assert!(kernel.lookup(fd).is_err(), "abortive close must not linger");
            let mut packets = Vec::new();
            kernel.egress(&mut packets);
            let mut sent = Vec::new();
            let mut next_seq = seq;
            let mut saw_fin = false;
            let mut saw_reset = false;
            for packet in packets {
                let Transport::Tcp(segment) = packet.payload else {
                    panic!("expected TCP");
                };
                assert!(!saw_reset, "reset must follow queued data and FIN");
                if segment.flags.rst {
                    assert_eq!(segment.seq, next_seq);
                    saw_reset = true;
                } else if !segment.payload.is_empty() || segment.flags.fin {
                    assert_eq!(segment.seq, next_seq);
                    assert!(!saw_fin, "data must precede FIN");
                    sent.extend_from_slice(&segment.payload);
                    next_seq += segment.payload.len() as u32;
                    if segment.flags.fin {
                        saw_fin = true;
                        next_seq += 1;
                    }
                }
            }
            assert_eq!(sent, b"reply"[..usize::from(window).min(5)]);
            assert_eq!(saw_fin, window > 5);
            assert!(saw_reset);
        }
    }

    #[test]
    fn reopened_window_has_a_full_retransmission_interval() {
        let threshold = 4;
        let cfg = KernelConfig::default()
            .send_buf_cap(1)
            .retx_threshold(threshold);
        let (mut kernel, fd, mut reply) = connected(cfg);
        let cx = &mut Context::from_waker(Waker::noop());
        assert_eq!(assert_ready_ok!(kernel.poll_send(fd, cx, b"x")), 1);
        let mut packets = Vec::new();
        kernel.egress(&mut packets);
        assert_eq!(packets.len(), 1);
        packets.clear();
        let Transport::Tcp(segment) = &mut reply.payload else {
            unreachable!();
        };
        segment.ack += 1;
        segment.window = 0;
        kernel.deliver(reply.clone());
        assert_eq!(assert_ready_ok!(kernel.poll_send(fd, cx, b"y")), 1);
        for _ in 0..threshold - 1 {
            kernel.egress(&mut packets);
        }
        assert!(packets.is_empty());

        let mut writer = task::spawn(());
        writer.enter(|cx, _| assert_pending!(kernel.poll_send(fd, cx, b"z")));
        let Transport::Tcp(segment) = &mut reply.payload else {
            unreachable!();
        };
        segment.window = 1;
        kernel.deliver(reply.clone());
        assert!(
            !writer.is_woken(),
            "window updates do not free send buffer space"
        );
        assert!(!kernel.readiness(fd).unwrap().writable);

        kernel.egress(&mut packets);
        assert_eq!(packets.len(), 1);
        let sent = packets.pop().unwrap();
        for _ in 0..threshold - 1 {
            kernel.egress(&mut packets);
            assert!(
                packets.is_empty(),
                "persist counter caused an early retransmit"
            );
        }
        kernel.egress(&mut packets);
        assert_eq!(packets, [sent]);

        let Transport::Tcp(segment) = &mut reply.payload else {
            unreachable!();
        };
        segment.ack += 1;
        kernel.deliver(reply);
        assert!(writer.is_woken());
        assert!(kernel.readiness(fd).unwrap().writable);
    }

    #[test]
    fn late_reset_preserves_data_on_a_closed_connection() {
        // Reading the 8-byte reply frees half the buffer, which would
        // advertise a window update if reads after FIN still sent one.
        let (mut kernel, fd, mut reply) = connected(KernelConfig::default().recv_buf_cap(16));
        let cx = &mut Context::from_waker(Waker::noop());
        assert_ready_ok!(kernel.poll_shutdown_write(fd, cx));
        kernel.egress(&mut Vec::new());
        let Transport::Tcp(segment) = &mut reply.payload else {
            unreachable!();
        };
        segment.ack += 1;
        segment.flags.fin = true;
        segment.payload = Bytes::from_static(b"response");
        kernel.deliver(reply.clone());
        assert_eq!(
            kernel.lookup(fd).unwrap().tcb.as_ref().unwrap().state,
            TcpState::Closed
        );
        kernel.egress(&mut Vec::new());

        let Transport::Tcp(segment) = &mut reply.payload else {
            unreachable!();
        };
        segment.flags = TcpFlags {
            rst: true,
            ..TcpFlags::default()
        };
        segment.seq += 9;
        segment.payload = Bytes::new();
        kernel.deliver(reply);

        let mut buf = [0; 8];
        assert_eq!(assert_ready_ok!(kernel.poll_recv(fd, cx, &mut buf)), 8);
        assert_eq!(&buf, b"response");
        assert_eq!(assert_ready_ok!(kernel.poll_recv(fd, cx, &mut buf)), 0);
        assert!(!kernel.readiness(fd).unwrap().error);
        let mut packets = Vec::new();
        kernel.egress(&mut packets);
        assert!(
            packets.is_empty(),
            "reads after FIN must not update the window"
        );
    }

    /// A client that emitted its SYN; the returned segment is the
    /// peer's valid SYN-ACK. Tests alter or replay it like a delayed
    /// packet from an earlier incarnation of the same tuple.
    fn connecting() -> (Kernel, Fd, Packet) {
        let mut k = Kernel::new();
        k.add_address("10.0.0.1".parse().unwrap());
        let fd = k.open(Domain::Inet, Type::Stream);
        let peer = Addr::Inet("10.0.0.2:80".parse().unwrap());
        assert!(k
            .poll_connect(fd, &mut Context::from_waker(Waker::noop()), &peer)
            .is_pending());
        let mut out = Vec::new();
        k.egress(&mut out);
        let syn = out.pop().unwrap();
        let Transport::Tcp(s) = syn.payload else {
            panic!("TCP")
        };
        let reply = Packet {
            src: syn.dst,
            dst: syn.src,
            ttl: 64,
            payload: Transport::Tcp(TcpSegment {
                src_port: s.dst_port,
                dst_port: s.src_port,
                seq: 1234,
                ack: s.seq.wrapping_add(1),
                flags: TcpFlags {
                    syn: true,
                    ack: true,
                    ..TcpFlags::default()
                },
                window: 1024,
                payload: Bytes::new(),
            }),
        };
        (k, fd, reply)
    }

    #[test]
    fn stale_syn_ack_does_not_establish_reused_tuple() {
        let (mut k, fd, valid) = connecting();
        let mut stale = valid.clone();
        let Transport::Tcp(s) = &mut stale.payload else {
            unreachable!()
        };
        s.ack = s.ack.wrapping_sub(65536);
        k.deliver(stale);
        assert_eq!(
            k.lookup(fd).unwrap().tcb.as_ref().unwrap().state,
            TcpState::SynSent
        );
        k.deliver(valid);
        assert_eq!(
            k.lookup(fd).unwrap().tcb.as_ref().unwrap().state,
            TcpState::Established
        );
    }

    #[test]
    fn stale_rst_does_not_refuse_reused_tuple() {
        let (mut k, fd, valid) = connecting();
        let mut stale = valid.clone();
        let Transport::Tcp(s) = &mut stale.payload else {
            unreachable!()
        };
        s.flags.syn = false;
        s.flags.rst = true;
        s.ack = s.ack.wrapping_sub(65536);
        k.deliver(stale);
        assert_eq!(
            k.lookup(fd).unwrap().tcb.as_ref().unwrap().state,
            TcpState::SynSent
        );
        k.deliver(valid);
        assert_eq!(
            k.lookup(fd).unwrap().tcb.as_ref().unwrap().state,
            TcpState::Established
        );
    }

    #[test]
    fn stale_rst_does_not_reset_established_connection() {
        let (mut k, fd, valid) = connecting();
        k.deliver(valid.clone());
        let mut stale = valid;
        let Transport::Tcp(s) = &mut stale.payload else {
            unreachable!()
        };
        s.flags.syn = false;
        s.flags.rst = true;
        s.seq = s.seq.wrapping_sub(65536);
        k.deliver(stale.clone());
        assert_eq!(
            k.lookup(fd).unwrap().tcb.as_ref().unwrap().state,
            TcpState::Established
        );
        let Transport::Tcp(s) = &mut stale.payload else {
            unreachable!()
        };
        s.seq = 1235;
        k.deliver(stale);
        assert!(k
            .lookup(fd)
            .unwrap()
            .tcb
            .as_ref()
            .unwrap()
            .aborted
            .is_some());
    }
}
