use super::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// A listener on the loopback.
async fn listen() -> net::TcpListener {
    net::TcpListener::bind("127.0.0.1:0").await.unwrap()
}

/// A connection to `listener`: the end that connected, and the end that
/// was accepted.
async fn connect(listener: &net::TcpListener) -> (net::TcpStream, net::TcpStream) {
    let addr = listener.local_addr().unwrap();
    let (connected, accepted) = tokio::join!(net::TcpStream::connect(addr), listener.accept());
    (connected.unwrap(), accepted.unwrap().0)
}

/// Sets both options of `stream`, and reads them back.
fn set_both(t: &mut Transcript, stream: &net::TcpStream) {
    t.note("turn nodelay on", stream.set_nodelay(true));
    t.note("nodelay", stream.nodelay());
    t.note("set the ttl to 9", stream.set_ttl(9));
    t.note("ttl", stream.ttl());
}

/// A stream starts with Nagle's algorithm on, whichever end it is.
async fn a_stream_starts_without_nodelay(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    t.note("the end that connected", client.nodelay());
    t.note("the end that was accepted", server.nodelay());
}

/// A stream starts with the TTL of the system, which Linux has at 64,
/// whichever end it is.
async fn a_stream_starts_with_the_ttl_of_the_system(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    t.note("the end that connected", client.ttl());
    t.note("the end that was accepted", server.ttl());
}

/// A listener starts with the TTL of the system as well.
async fn a_listener_starts_with_the_ttl_of_the_system(t: &mut Transcript) {
    let listener = listen().await;
    t.note("ttl", listener.ttl());
}

/// `nodelay` tells what `set_nodelay` set last.
async fn nodelay_reads_back_as_set(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    t.note("turn it on", client.set_nodelay(true));
    t.note("nodelay", client.nodelay());
    t.note("turn it off", client.set_nodelay(false));
    t.note("nodelay", client.nodelay());
}

/// A TTL from 1 to 255 is taken, and `ttl` tells it.
async fn a_ttl_reads_back_as_set(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    t.note("set to 1", client.set_ttl(1));
    t.note("ttl", client.ttl());
    t.note("set to 255", client.set_ttl(255));
    t.note("ttl", client.ttl());
}

/// A listener takes a TTL from 1 to 255 too.
async fn a_listener_ttl_reads_back_as_set(t: &mut Transcript) {
    let listener = listen().await;
    t.note("set to 1", listener.set_ttl(1));
    t.note("ttl", listener.ttl());
    t.note("set to 255", listener.set_ttl(255));
    t.note("ttl", listener.ttl());
}

/// An option belongs to one end of a connection. Set on the end that was
/// accepted, it is read back there, and the other end keeps its own.
async fn an_option_stays_on_the_end_it_was_set_on(t: &mut Transcript) {
    let (client, server) = tcp_pair().await;
    t.note("turn nodelay on", server.set_nodelay(true));
    t.note("set the ttl to 7", server.set_ttl(7));
    t.note("nodelay, where it was set", server.nodelay());
    t.note("ttl, where it was set", server.ttl());
    t.note("nodelay, on the other end", client.nodelay());
    t.note("ttl, on the other end", client.ttl());
}

/// A TTL of 0 is refused, and the TTL stays what it was.
async fn a_ttl_of_zero_is_refused(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    t.note("set to 0", client.set_ttl(0));
    t.note("ttl", client.ttl());
}

/// A TTL is one byte: what is above 255 is refused, and the TTL stays
/// what it was.
async fn a_ttl_above_255_is_refused(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    t.note("set to 9", client.set_ttl(9));
    t.note("set to 256", client.set_ttl(256));
    t.note("set to i32::MAX", client.set_ttl(i32::MAX as u32));
    t.note("set to u32::MAX - 1", client.set_ttl(u32::MAX - 1));
    t.note("ttl", client.ttl());
}

/// `u32::MAX` reaches Linux as -1, which asks for the TTL of the system
/// again: it is taken, and the TTL that was set is gone.
async fn a_ttl_of_u32_max_brings_back_the_default(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    t.note("set to 9", client.set_ttl(9));
    t.note("set to u32::MAX", client.set_ttl(u32::MAX));
    t.note("ttl", client.ttl());
}

/// A listener refuses a TTL of 0 as a stream does.
async fn a_listener_refuses_a_ttl_of_zero(t: &mut Transcript) {
    let listener = listen().await;
    t.note("set to 0", listener.set_ttl(0));
    t.note("ttl", listener.ttl());
}

/// A listener refuses a TTL above 255 as a stream does.
async fn a_listener_refuses_a_ttl_above_255(t: &mut Transcript) {
    let listener = listen().await;
    t.note("set to 9", listener.set_ttl(9));
    t.note("set to 256", listener.set_ttl(256));
    t.note("set to i32::MAX", listener.set_ttl(i32::MAX as u32));
    t.note("set to u32::MAX - 1", listener.set_ttl(u32::MAX - 1));
    t.note("ttl", listener.ttl());
}

/// A listener goes back to the TTL of the system for `u32::MAX` as a
/// stream does.
async fn a_listener_ttl_of_u32_max_brings_back_the_default(t: &mut Transcript) {
    let listener = listen().await;
    t.note("set to 9", listener.set_ttl(9));
    t.note("set to u32::MAX", listener.set_ttl(u32::MAX));
    t.note("ttl", listener.ttl());
}

/// A stream is accepted with the TTL of its listener. The end that
/// connected has its own.
async fn an_accepted_stream_takes_the_ttl_of_its_listener(t: &mut Transcript) {
    let listener = listen().await;
    t.note("set the listener to 33", listener.set_ttl(33));
    let (client, server) = connect(&listener).await;
    t.note("the accepted stream", server.ttl());
    t.note("the stream that connected", client.ttl());
}

/// The TTL is taken when the connection is made, not when it is accepted:
/// one that waits to be accepted has it already.
async fn a_connection_has_its_ttl_before_it_is_accepted(t: &mut Transcript) {
    let listener = listen().await;
    let addr = listener.local_addr().unwrap();
    let _client = net::TcpStream::connect(addr).await.unwrap();
    settle().await;
    t.note("set the listener to 33", listener.set_ttl(33));
    let (server, _) = listener.accept().await.unwrap();
    t.note("the accepted stream", server.ttl());
}

/// What a listener is set to later does not reach a stream that it has
/// accepted.
async fn a_listener_set_later_leaves_an_accepted_stream(t: &mut Transcript) {
    let listener = listen().await;
    let (_client, server) = connect(&listener).await;
    t.note("set the listener to 33", listener.set_ttl(33));
    t.note("the accepted stream", server.ttl());
}

/// What an accepted stream is set to stays with it: it reaches neither
/// the listener nor the stream that is accepted next.
async fn an_accepted_stream_set_later_leaves_its_listener(t: &mut Transcript) {
    let listener = listen().await;
    let (_client, server) = connect(&listener).await;
    t.note("set the accepted stream to 33", server.set_ttl(33));
    t.note("the listener", listener.ttl());
    let (_next_client, next) = connect(&listener).await;
    t.note("the stream accepted next", next.ttl());
}

/// What was set stays set when the peer closes.
async fn options_are_kept_when_the_peer_closes(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    t.note("turn nodelay on", client.set_nodelay(true));
    t.note("set the ttl to 9", client.set_ttl(9));
    drop(server);
    settle().await;
    t.note("nodelay", client.nodelay());
    t.note("ttl", client.ttl());
    t.note("read", client.read(&mut [0; 1]).await);
}

/// A stream whose peer has closed still takes options.
async fn options_can_be_set_after_the_peer_closed(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    drop(server);
    settle().await;
    set_both(t, &client);
    t.note("read", client.read(&mut [0; 1]).await);
}

/// A stream whose peer has reset the connection still takes options, and
/// they leave the error where it is: the next read gets it.
async fn options_can_be_set_after_the_peer_reset(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    client.write_all(b"unread").await.unwrap();
    settle().await;
    drop(server);
    settle().await;
    set_both(t, &client);
    t.note("read", client.read(&mut [0; 1]).await);
}

/// A stream that is closed in both directions still takes options.
async fn options_can_be_set_once_both_ends_closed(t: &mut Transcript) {
    let (mut client, server) = tcp_pair().await;
    t.note("shutdown", client.shutdown().await);
    drop(server);
    settle().await;
    set_both(t, &client);
    t.note("read", client.read(&mut [0; 1]).await);
}

/// Nagle's algorithm decides when a small write leaves, not what arrives.
async fn small_writes_get_across_with_nodelay_and_without(t: &mut Transcript) {
    let (mut client, mut server) = tcp_pair().await;
    let mut buf = [0; 3];
    for (label, nodelay) in [("with nodelay", true), ("without nodelay", false)] {
        client.set_nodelay(nodelay).unwrap();
        for byte in [b"a", b"b", b"c"] {
            client.write_all(byte).await.unwrap();
        }
        let read = server.read_exact(&mut buf).await;
        t.note(label, read.map(|_| Bytes(buf)));
    }
}

/// Nothing on the loopback is a hop: with a TTL of 1 a connection is
/// still made, and bytes still cross it both ways.
async fn a_ttl_of_one_is_enough_on_the_loopback(t: &mut Transcript) {
    let listener = listen().await;
    t.note("set the listener to 1", listener.set_ttl(1));
    let (mut client, mut server) = connect(&listener).await;
    t.note("set the client to 1", client.set_ttl(1));
    t.note("set the server to 1", server.set_ttl(1));
    let mut buf = [0; 4];
    t.note("write", client.write_all(b"ping").await);
    let read = server.read_exact(&mut buf).await;
    t.note("read", read.map(|_| Bytes(buf)));
    t.note("write back", server.write_all(b"pong").await);
    let read = client.read_exact(&mut buf).await;
    t.note("read back", read.map(|_| Bytes(buf)));
}

/// The halves of a stream are one socket: an option set through one is
/// read through the other, and through the stream once they are reunited.
async fn the_halves_of_a_stream_share_its_options(t: &mut Transcript) {
    let (client, _server) = tcp_pair().await;
    let (read_half, write_half) = client.into_split();
    let read: &net::TcpStream = read_half.as_ref();
    let write: &net::TcpStream = write_half.as_ref();
    t.note("turn nodelay on, by the read half", read.set_nodelay(true));
    t.note("nodelay, by the write half", write.nodelay());
    t.note("set the ttl to 9, by the write half", write.set_ttl(9));
    t.note("ttl, by the read half", read.ttl());
    let client = read_half.reunite(write_half).unwrap();
    t.note("nodelay, by the stream", client.nodelay());
    t.note("ttl, by the stream", client.ttl());
}

/// The TTL is an option of IPv4, and Linux lets a stream over IPv6 have
/// it all the same.
async fn an_ipv6_stream_has_a_ttl_as_well(t: &mut Transcript) {
    let listener = net::TcpListener::bind("[::1]:0").await.unwrap();
    let (client, _server) = connect(&listener).await;
    t.note("ttl", client.ttl());
    t.note("set to 9", client.set_ttl(9));
    t.note("ttl", client.ttl());
}

cases!(
    a_stream_starts_without_nodelay,
    a_stream_starts_with_the_ttl_of_the_system,
    a_listener_starts_with_the_ttl_of_the_system,
    nodelay_reads_back_as_set,
    a_ttl_reads_back_as_set,
    a_listener_ttl_reads_back_as_set,
    an_option_stays_on_the_end_it_was_set_on,
    a_ttl_of_zero_is_refused,
    a_ttl_above_255_is_refused,
    a_ttl_of_u32_max_brings_back_the_default,
    a_listener_refuses_a_ttl_of_zero,
    a_listener_refuses_a_ttl_above_255,
    a_listener_ttl_of_u32_max_brings_back_the_default,
    an_accepted_stream_takes_the_ttl_of_its_listener,
    a_connection_has_its_ttl_before_it_is_accepted,
    a_listener_set_later_leaves_an_accepted_stream,
    an_accepted_stream_set_later_leaves_its_listener,
    options_are_kept_when_the_peer_closes,
    options_can_be_set_after_the_peer_closed,
    options_can_be_set_after_the_peer_reset,
    options_can_be_set_once_both_ends_closed,
    small_writes_get_across_with_nodelay_and_without,
    a_ttl_of_one_is_enough_on_the_loopback,
    the_halves_of_a_stream_share_its_options,
    an_ipv6_stream_has_a_ttl_as_well,
);
