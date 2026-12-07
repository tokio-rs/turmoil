use super::*;
use std::io::{self, ErrorKind};
use std::net::SocketAddr;
use tokio::io::{
    copy, copy_bidirectional, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
    BufReader, BufStream,
};
use tokio::task::{spawn_local, yield_now};

/// A listener on the loopback, and where it listens.
async fn listen() -> (net::TcpListener, SocketAddr) {
    let listener = net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    (listener, addr)
}

/// A connection to `listener`: the end that connected, and the end that
/// was accepted.
async fn connect_to(listener: &net::TcpListener) -> (net::TcpStream, net::TcpStream) {
    let addr = listener.local_addr().unwrap();
    let (connected, accepted) = tokio::join!(net::TcpStream::connect(addr), listener.accept());
    (connected.unwrap(), accepted.unwrap().0)
}

/// Bytes to send, `len` of them, in a pattern that a shift would show.
fn payload(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// Writes back what `stream` sends until its peer is done sending, and
/// tells how many bytes that was.
async fn echo(mut stream: net::TcpStream) -> io::Result<u64> {
    let (mut reader, mut writer) = stream.split();
    copy(&mut reader, &mut writer).await
}

/// An echo server for `clients` connections, each in a task of its own.
/// It tells what each task came to, in the order of the connections.
async fn echo_server(listener: net::TcpListener, clients: usize) -> Vec<io::Result<u64>> {
    let mut tasks = Vec::new();
    for _ in 0..clients {
        let (stream, _) = listener.accept().await.unwrap();
        tasks.push(tokio::spawn(echo(stream)));
    }
    let mut echoed = Vec::new();
    for task in tasks {
        echoed.push(task.await.unwrap());
    }
    echoed
}

/// An echo server with a task for each connection serves one client after
/// another.
async fn an_echo_server_serves_one_client_after_another(t: &mut Transcript) {
    let (listener, addr) = listen().await;
    let server = tokio::spawn(echo_server(listener, 3));
    for word in ["one", "two", "three"] {
        let mut client = net::TcpStream::connect(addr).await.unwrap();
        client.write_all(word.as_bytes()).await.unwrap();
        let mut heard = vec![0; word.len()];
        let read = client.read_exact(&mut heard).await;
        t.note("echo", read.map(|_| Bytes(&heard)));
        client.shutdown().await.unwrap();
        t.note("once the client is done", client.read(&mut heard).await);
    }
    t.note("the server echoed", server.await.unwrap());
}

/// The connections of an echo server do not wait for one another: each
/// client hears its own words, whoever spoke first.
async fn an_echo_server_serves_clients_at_the_same_time(t: &mut Transcript) {
    let (listener, addr) = listen().await;
    let server = tokio::spawn(echo_server(listener, 3));
    let mut clients = Vec::new();
    for _ in 0..3 {
        clients.push(net::TcpStream::connect(addr).await.unwrap());
    }
    let words = ["one", "two", "three"];
    for (client, word) in clients.iter_mut().zip(words) {
        client.write_all(word.as_bytes()).await.unwrap();
    }
    // The last to speak is the first to listen.
    for (client, word) in clients.iter_mut().zip(words).rev() {
        let mut heard = vec![0; word.len()];
        let read = client.read_exact(&mut heard).await;
        t.note("echo", read.map(|_| Bytes(heard)));
    }
    drop(clients);
    t.note("the server echoed", server.await.unwrap());
}

/// A client that leaves without waiting for its echo is no failure of the
/// server's: the stream had ended, and what was written back went nowhere.
async fn an_echo_server_is_left_by_a_client_that_does_not_listen(t: &mut Transcript) {
    let (listener, addr) = listen().await;
    let server = tokio::spawn(echo_server(listener, 1));
    let mut client = net::TcpStream::connect(addr).await.unwrap();
    client.write_all(b"one").await.unwrap();
    drop(client);
    t.note("the server echoed", server.await.unwrap());
}

/// A server of lines: it answers each with the same in capitals, and
/// "quit" with "bye" and nothing more. It tells the lines it answered.
async fn shout(stream: net::TcpStream) -> io::Result<Vec<String>> {
    let (reader, mut writer) = stream.into_split();
    let mut lines = BufReader::new(reader).lines();
    let mut answered = Vec::new();
    while let Some(line) = lines.next_line().await? {
        if line == "quit" {
            writer.write_all(b"bye\n").await?;
            break;
        }
        let answer = format!("{}\n", line.to_uppercase());
        writer.write_all(answer.as_bytes()).await?;
        answered.push(line);
    }
    Ok(answered)
}

/// A protocol of lines through a `BufReader` and `lines()`: each line has
/// its answer, and the stream ends when the server has said bye.
async fn a_line_has_its_answer_through_a_buffered_reader(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    let server = tokio::spawn(shout(server));
    let (reader, mut writer) = client.into_split();
    let mut answers = BufReader::new(reader).lines();
    for line in ["hello\n", "how are you\n", "quit\n"] {
        writer.write_all(line.as_bytes()).await.unwrap();
        t.note("answer", answers.next_line().await);
    }
    t.note("after the last", answers.next_line().await);
    t.note("the server answered", server.await.unwrap());
}

/// Requests that are written before any answer is read are answered one
/// at a time, in their order.
async fn pipelined_requests_are_answered_in_order(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    let server = tokio::spawn(shout(server));
    let (reader, mut writer) = client.into_split();
    let mut answers = BufReader::new(reader).lines();
    writer.write_all(b"one\ntwo\nthree\n").await.unwrap();
    for _ in 0..3 {
        t.note("answer", answers.next_line().await);
    }
    drop(writer);
    t.note("once the client is done", answers.next_line().await);
    t.note("the server answered", server.await.unwrap());
}

/// Writes a frame: the length of `payload` in four bytes, and `payload`.
async fn write_frame<W: AsyncWrite + Unpin>(to: &mut W, payload: &[u8]) -> io::Result<()> {
    to.write_u32(payload.len() as u32).await?;
    to.write_all(payload).await?;
    to.flush().await
}

/// Reads a frame, as `write_frame` writes it.
async fn read_frame<R: AsyncRead + Unpin>(from: &mut R) -> io::Result<Vec<u8>> {
    let len = from.read_u32().await?;
    let mut payload = vec![0; len as usize];
    from.read_exact(&mut payload).await?;
    Ok(payload)
}

/// A server of frames: it answers each with the same bytes in reverse.
/// It tells how many it answered, and how the next one failed to come.
async fn reverse_frames<S: AsyncRead + AsyncWrite + Unpin>(mut stream: S) -> (usize, io::Error) {
    let mut answered = 0;
    loop {
        let answer = async {
            let mut frame = read_frame(&mut stream).await?;
            frame.reverse();
            write_frame(&mut stream, &frame).await
        };
        match answer.await {
            Ok(()) => answered += 1,
            Err(error) => return (answered, error),
        }
    }
}

/// Frames with their length in front go there and back through buffered
/// streams: a small one, an empty one, and one larger than the buffers.
async fn frames_go_there_and_back(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    let server = tokio::spawn(reverse_frames(BufStream::new(server)));
    let mut client = BufStream::new(client);
    for frame in [b"hello".to_vec(), Vec::new(), payload(1 << 20)] {
        write_frame(&mut client, &frame).await.unwrap();
        t.note("answer", read_frame(&mut client).await.map(Bytes));
    }
    client.shutdown().await.unwrap();
    t.note("the server", server.await.unwrap());
}

/// Requests written ahead of a half-close are all answered: the end of
/// the stream comes after them, and each is read alone from the rest.
async fn pipelined_frames_ahead_of_a_half_close_are_all_answered(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    let server = tokio::spawn(reverse_frames(server));
    let mut burst = Vec::new();
    for request in ["one", "two", "three"] {
        write_frame(&mut burst, request.as_bytes()).await.unwrap();
    }
    client.write_all(&burst).await.unwrap();
    client.shutdown().await.unwrap();
    for _ in 0..3 {
        t.note("answer", read_frame(&mut client).await.map(Bytes));
    }
    t.note("after the last", read_frame(&mut client).await.map(Bytes));
    t.note("the server", server.await.unwrap());
}

/// A client that shuts down its side ends its request, and still reads
/// the response: only one direction of the connection is closed.
async fn a_half_close_ends_the_request_and_not_the_response(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let server = tokio::spawn(async move {
        let mut request = Vec::new();
        server.read_to_end(&mut request).await?;
        server.write_all(b"half past ten").await?;
        io::Result::Ok(request)
    });
    client.write_all(b"what time is it").await.unwrap();
    t.note("the client shuts down", client.shutdown().await);
    let mut response = Vec::new();
    let read = client.read_to_end(&mut response).await;
    t.note("the response", read.map(|_| Bytes(response)));
    t.note("the request", server.await.unwrap().map(Bytes));
}

/// The response to a half-closed client may be more than the buffers of
/// the connection hold: it arrives whole.
async fn a_half_closed_client_gets_a_large_response_whole(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let server = tokio::spawn(async move {
        let mut request = Vec::new();
        server.read_to_end(&mut request).await?;
        server.write_all(&payload(1 << 20)).await
    });
    client.write_all(b"all of it").await.unwrap();
    client.shutdown().await.unwrap();
    let mut response = Vec::new();
    let read = client.read_to_end(&mut response).await;
    t.note("the response", read.map(|_| Bytes(response)));
    t.note("the server", server.await.unwrap());
}

/// A server that answers and closes with the request unread resets the
/// connection: the client reads the response first, and then the reset.
async fn a_response_is_read_before_the_reset_that_follows_it(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"a long story").await.unwrap();
    server.write_all(b"too long").await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    let mut response = Vec::new();
    let read = client.read_to_end(&mut response).await;
    t.note("reading the response", read);
    t.note("what was read of it", Bytes(response));
}

/// A server that answers, shuts down and closes with the request unread
/// has sent it all before the reset: the client reads it, and no error.
async fn a_response_that_was_shut_down_is_read_to_its_end(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    client.write_all(b"a long story").await.unwrap();
    settle().await;
    server.write_all(b"too long").await.unwrap();
    server.shutdown().await.unwrap();
    drop(server);
    settle().await;
    let mut response = Vec::new();
    let read = client.read_to_end(&mut response).await;
    t.note("reading the response", read);
    t.note("what was read of it", Bytes(response));
}

/// A connection that the server closed takes the next request without
/// complaint: the end of the stream is what tells the client to ask again.
async fn a_request_on_a_connection_the_server_closed_has_no_answer(t: &mut Transcript) {
    let (listener, _) = listen().await;
    let (mut client, idle) = connect_to(&listener).await;
    drop(idle);
    settle().await;
    t.note("the request", client.write_all(b"ping").await);
    let mut buf = [0; 4];
    t.note("the answer", client.read(&mut buf).await);
    let (mut client, mut server) = connect_to(&listener).await;
    client.write_all(b"ping").await.unwrap();
    server.read_exact(&mut buf).await.unwrap();
    server.write_all(b"pong").await.unwrap();
    let read = client.read_exact(&mut buf).await;
    t.note("the answer on a new connection", read.map(|_| Bytes(buf)));
}

/// A server that starts again takes its port back while a connection of
/// its old self is still open: both go on.
async fn a_server_starts_again_on_its_port_with_a_connection_open(t: &mut Transcript) {
    let (listener, addr) = listen().await;
    let (mut old_client, mut old_server) = connect_to(&listener).await;
    drop(listener);
    let listener = net::TcpListener::bind(addr).await;
    let bound = listener.as_ref().map(|_| ());
    t.note("the server binds its port again", bound);
    let Ok(listener) = listener else { return };
    let (mut client, mut server) = connect_to(&listener).await;
    old_client.write_all(b"old").await.unwrap();
    client.write_all(b"new").await.unwrap();
    let mut buf = [0; 3];
    let read = old_server.read_exact(&mut buf).await;
    t.note("on the old connection", read.map(|_| Bytes(buf)));
    let read = server.read_exact(&mut buf).await;
    t.note("on the new one", read.map(|_| Bytes(buf)));
}

/// A server that asks who its client was once both have shut down gets
/// no answer: the connection is over, and the address of its peer with it.
async fn a_server_cannot_tell_who_its_client_was_once_both_are_done(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    t.note("while both are open", server.peer_addr());
    client.shutdown().await.unwrap();
    t.note("the client's stream ends", server.read(&mut [0; 4]).await);
    t.note("once the client is done", server.peer_addr());
    server.shutdown().await.unwrap();
    settle().await;
    t.note("once both are", server.peer_addr());
}

/// A proxy for one connection: what comes in on `front` goes on to
/// `upstream`, and what comes back goes back. It tells how many bytes
/// went each way.
async fn relay(front: net::TcpListener, upstream: SocketAddr) -> io::Result<(u64, u64)> {
    let (mut inbound, _) = front.accept().await?;
    let mut outbound = net::TcpStream::connect(upstream).await?;
    copy_bidirectional(&mut inbound, &mut outbound).await
}

/// A proxy that copies both ways between two connections carries a
/// request and its response, and the half-close that ends each.
async fn a_proxy_carries_a_request_and_its_response(t: &mut Transcript) {
    let (upstream, upstream_addr) = listen().await;
    let (front, front_addr) = listen().await;
    let proxy = tokio::spawn(relay(front, upstream_addr));
    let server = tokio::spawn(async move {
        let (mut stream, _) = upstream.accept().await?;
        let mut request = Vec::new();
        stream.read_to_end(&mut request).await?;
        stream.write_all(b"half past ten").await?;
        io::Result::Ok(request)
    });
    let mut client = net::TcpStream::connect(front_addr).await.unwrap();
    client.write_all(b"what time is it").await.unwrap();
    client.shutdown().await.unwrap();
    let mut response = Vec::new();
    let read = client.read_to_end(&mut response).await;
    t.note("the response", read.map(|_| Bytes(response)));
    t.note("the request", server.await.unwrap().map(Bytes));
    t.note("the proxy copied", proxy.await.unwrap());
}

/// What a proxy carries may be more than the buffers on its way hold, in
/// both directions at once.
async fn a_proxy_carries_more_than_the_buffers_hold(t: &mut Transcript) {
    let (upstream, upstream_addr) = listen().await;
    let (front, front_addr) = listen().await;
    let proxy = tokio::spawn(relay(front, upstream_addr));
    let server = tokio::spawn(echo_server(upstream, 1));
    let client = net::TcpStream::connect(front_addr).await.unwrap();
    let (mut reader, mut writer) = client.into_split();
    let sent = payload(1 << 20);
    let write = async {
        writer.write_all(&sent).await?;
        writer.shutdown().await
    };
    let mut echoed = Vec::new();
    let (written, read) = tokio::join!(write, reader.read_to_end(&mut echoed));
    t.note("the client writes", written);
    t.note("the echo", read.map(|_| Bytes(echoed)));
    t.note("the server echoed", server.await.unwrap());
    t.note("the proxy copied", proxy.await.unwrap());
}

/// A proxy that cannot reach its upstream gives up its client, whose
/// request it has not read: the client's connection is reset.
async fn a_proxy_without_an_upstream_resets_its_client(t: &mut Transcript) {
    let (front, front_addr) = listen().await;
    let upstream_addr = unused_addr().await;
    let mut client = net::TcpStream::connect(front_addr).await.unwrap();
    client.write_all(b"what time is it").await.unwrap();
    t.note("the proxy", relay(front, upstream_addr).await);
    let mut response = Vec::new();
    t.note("the response", client.read_to_end(&mut response).await);
}

/// An address that no UDP socket has: one that a socket had, and gave up.
async fn unused_udp_addr() -> SocketAddr {
    let socket = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    socket.local_addr().unwrap()
}

/// A UDP server for one request: it answers "pong" to whoever asked.
async fn pong(server: net::UdpSocket) -> io::Result<usize> {
    let (_, from) = server.recv_from(&mut [0; 16]).await?;
    server.send_to(b"pong", from).await
}

/// The next datagram on `socket`: what it holds, and who sent it.
async fn reply_from(socket: &net::UdpSocket) -> io::Result<(Bytes<Vec<u8>>, SocketAddr)> {
    let mut buf = [0; 16];
    let (len, from) = socket.recv_from(&mut buf).await?;
    Ok((Bytes(buf[..len].to_vec()), from))
}

/// The next datagram from the peer that `socket` connected to.
async fn reply(socket: &net::UdpSocket) -> io::Result<Bytes<Vec<u8>>> {
    let mut buf = [0; 16];
    let len = socket.recv(&mut buf).await?;
    Ok(Bytes(buf[..len].to_vec()))
}

/// A request over UDP that the server loses has no answer: the client
/// times out, sends it again, and has its reply.
async fn a_udp_request_is_sent_again_after_a_time_out(t: &mut Transcript) {
    let server = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let client = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    // The server loses the first request that reaches it.
    let server = tokio::spawn(async move {
        server.recv_from(&mut [0; 16]).await?;
        pong(server).await
    });
    client.send_to(b"ping", addr).await.unwrap();
    t.note("the first try", soon(reply_from(&client)).await);
    client.send_to(b"ping", addr).await.unwrap();
    t.note("the second try", reply_from(&client).await);
    t.note("the server", server.await.unwrap());
}

/// A UDP socket that is not connected hears nothing of a request to a port
/// that nobody has: it times out, and is answered once the server is up.
async fn a_udp_client_times_out_until_its_server_is_up(t: &mut Transcript) {
    let client = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = unused_udp_addr().await;
    t.note("send", client.send_to(b"ping", addr).await);
    t.note("before the server is up", soon(reply_from(&client)).await);
    let server = net::UdpSocket::bind(addr).await.unwrap();
    let server = tokio::spawn(pong(server));
    t.note("send again", client.send_to(b"ping", addr).await);
    t.note("once it is", reply_from(&client).await);
    t.note("the server", server.await.unwrap());
}

/// A connected UDP socket is told when nobody has the port it sent to:
/// its next receive is refused. It is answered once the server is up.
///
/// A receive tells the refusal as of Tokio 1.51.1. One of an older Tokio
/// waits for a datagram alone and leaves the refusal to the next send,
/// which is not what this case records.
async fn a_connected_udp_client_is_refused_until_its_server_is_up(t: &mut Transcript) {
    let client = net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = unused_udp_addr().await;
    t.note("connect", client.connect(addr).await);
    t.note("send", client.send(b"ping").await);
    t.note("before the server is up", soon(reply(&client)).await);
    let server = net::UdpSocket::bind(addr).await.unwrap();
    let server = tokio::spawn(pong(server));
    t.note("send again", client.send(b"ping").await);
    t.note("once it is", reply(&client).await);
    t.note("the server", server.await.unwrap());
}

/// An echo server that never ends: one connection at a time.
async fn echo_for_ever(listener: net::TcpListener) {
    loop {
        let (stream, _) = listener.accept().await.unwrap();
        echo(stream).await.unwrap();
    }
}

/// Notes what comes back of a ping to the echo server at `addr`, over a
/// connection that stays open for as long as the caller keeps it.
async fn ping(t: &mut Transcript, addr: SocketAddr) -> net::TcpStream {
    let mut client = net::TcpStream::connect(addr).await.unwrap();
    client.write_all(b"ping").await.unwrap();
    let mut heard = [0; 4];
    let read = client.read_exact(&mut heard).await;
    t.note("echo", read.map(|_| Bytes(heard)));
    client
}

/// Has this process leave no core dump when it aborts, which is how the
/// simulated run of the next case ends. Where the system hands core dumps
/// to a handler, a process is not gone until the handler is done with it,
/// and that can take longer than a run is waited for.
fn no_core_dump() {
    let (rlim_cur, rlim_max) = (0, 0);
    let none = libc::rlimit { rlim_cur, rlim_max };
    // SAFETY: the limit is plain data, and it is this process's to lower.
    unsafe { libc::setrlimit(libc::RLIMIT_CORE, &none) };
}

/// A server still serving a connection in a task of the runtime when the
/// case ends has no say in it: the runtime drops the task and its sockets.
async fn a_task_still_serving_a_connection_when_the_case_ends(t: &mut Transcript) {
    no_core_dump();
    let (listener, addr) = listen().await;
    tokio::spawn(echo_for_ever(listener));
    let _open = ping(t, addr).await;
}

/// The same with a task for each connection, as echo servers have it: the
/// runtime drops them all, each with the one socket it holds.
///
/// How those sockets close is after the last line of a transcript, so a
/// simulation that matches here need not close them well: under
/// `fixture::lo` each still panics as it closes, as the gap of the case
/// above tells, and Tokio catches the one panic of a task.
async fn a_task_for_each_connection_still_serving_when_the_case_ends(t: &mut Transcript) {
    let (listener, addr) = listen().await;
    tokio::spawn(echo_server(listener, usize::MAX));
    let _open = ping(t, addr).await;
}

/// The same server in a task of the thread: it is dropped with the case.
async fn a_local_task_still_serving_a_connection_when_the_case_ends(t: &mut Transcript) {
    let (listener, addr) = listen().await;
    spawn_local(echo_for_ever(listener));
    let _open = ping(t, addr).await;
}

/// Waiting for bytes by trying to read and yielding in between: a yield is
/// a turn of the reactor, which sees what has arrived, and the loop ends.
async fn a_loop_of_try_read_and_yield_now_gets_the_bytes(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"hello").await.unwrap();
    let mut buf = [0; 16];
    let read = loop {
        match client.try_read(&mut buf) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => yield_now().await,
            read => break read,
        }
    };
    t.note("read", read.map(|len| Bytes(&buf[..len])));
}

/// Waiting for bytes by waiting to be readable and trying then, as the
/// documentation of `try_read` has it.
async fn a_loop_of_readable_and_try_read_gets_the_bytes(t: &mut Transcript) {
    let (client, mut server) = tcp_pair().await;
    server.write_all(b"hello").await.unwrap();
    let mut buf = [0; 16];
    let read = loop {
        client.readable().await.unwrap();
        match client.try_read(&mut buf) {
            Err(error) if error.kind() == ErrorKind::WouldBlock => continue,
            read => break read,
        }
    };
    t.note("read", read.map(|len| Bytes(&buf[..len])));
}

cases!(
    an_echo_server_serves_one_client_after_another,
    an_echo_server_serves_clients_at_the_same_time,
    an_echo_server_is_left_by_a_client_that_does_not_listen,
    a_line_has_its_answer_through_a_buffered_reader,
    pipelined_requests_are_answered_in_order,
    frames_go_there_and_back,
    pipelined_frames_ahead_of_a_half_close_are_all_answered,
    a_half_close_ends_the_request_and_not_the_response,
    a_half_closed_client_gets_a_large_response_whole,
    a_response_is_read_before_the_reset_that_follows_it,
    a_response_that_was_shut_down_is_read_to_its_end,
    a_request_on_a_connection_the_server_closed_has_no_answer,
    a_server_starts_again_on_its_port_with_a_connection_open,
    a_server_cannot_tell_who_its_client_was_once_both_are_done,
    a_proxy_carries_a_request_and_its_response,
    a_proxy_carries_more_than_the_buffers_hold,
    a_proxy_without_an_upstream_resets_its_client,
    a_udp_request_is_sent_again_after_a_time_out,
    a_udp_client_times_out_until_its_server_is_up,
    a_connected_udp_client_is_refused_until_its_server_is_up,
    a_task_still_serving_a_connection_when_the_case_ends,
    a_task_for_each_connection_still_serving_when_the_case_ends,
    a_local_task_still_serving_a_connection_when_the_case_ends,
    a_loop_of_try_read_and_yield_now_gets_the_bytes,
    a_loop_of_readable_and_try_read_gets_the_bytes,
);
