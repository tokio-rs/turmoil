use super::io_uring::squeue::Flags;
use super::io_uring::{cqueue, opcode, squeue, types, IoUring};
use super::*;
use std::io;
use std::os::fd::AsRawFd;
use tokio::io::Interest;

/// The `user_data` of no operation of a case.
const NOBODY: u64 = 12345;

/// The file of a case: it holds `content`, and is open to read and to
/// write.
fn file(t: &Transcript, content: &[u8]) -> std_fs::File {
    let path = t.path("file");
    std_fs::write(&path, content).unwrap();
    let mut options = std_fs::OpenOptions::new();
    options.read(true).write(true).open(path).unwrap()
}

/// What the file of a case holds.
fn held(t: &Transcript) -> io::Result<Bytes<Vec<u8>>> {
    std_fs::read(t.path("file")).map(Bytes)
}

/// A write of `bytes` to `file`, at `offset`.
fn write(file: &std_fs::File, bytes: &'static [u8], offset: u64) -> squeue::Entry {
    let fd = types::Fd(file.as_raw_fd());
    let write = opcode::Write::new(fd, bytes.as_ptr(), bytes.len() as u32);
    write.offset(offset).build()
}

/// A read from the start of `file` that fills `buf`.
fn read(file: &std_fs::File, buf: &mut [u8]) -> squeue::Entry {
    let fd = types::Fd(file.as_raw_fd());
    opcode::Read::new(fd, buf.as_mut_ptr(), buf.len() as u32).build()
}

fn fsync(file: &std_fs::File) -> squeue::Entry {
    opcode::Fsync::new(types::Fd(file.as_raw_fd())).build()
}

/// A write to a descriptor that is not open, which fails with EBADF.
fn doomed() -> squeue::Entry {
    opcode::Write::new(types::Fd(-1), b"hello".as_ptr(), 5).build()
}

fn cancel(user_data: u64) -> squeue::Entry {
    opcode::AsyncCancel::new(user_data).build()
}

/// Puts `entry` on the submission queue of `ring`, unless that is full.
fn push(ring: &mut IoUring, entry: &squeue::Entry) -> Result<(), String> {
    // SAFETY: the case keeps the buffer of the entry alive, and in place,
    // until it has reaped the completion.
    let pushed = unsafe { ring.submission().push(entry) };
    pushed.map_err(|full| full.to_string())
}

/// Waits for `count` completions: what each came to, in the order of
/// their `user_data`.
async fn completions(ring: &mut IoUring, count: usize) -> Vec<Ret> {
    let mut reaped = reap(ring, count).await;
    reaped.sort_by_key(cqueue::Entry::user_data);
    reaped.iter().map(|done| Ret(done.result())).collect()
}

/// Submits `entry` alone, and waits for what it comes to.
async fn alone(ring: &mut IoUring, entry: squeue::Entry) -> Ret {
    push(ring, &entry).unwrap();
    ring.submit().unwrap();
    completions(ring, 1).await.remove(0)
}

/// Lets the ring come to rest. The kernel may run an operation on a
/// thread of its own, which still holds the operation for a moment after
/// its completion is there: a cancel finds it then, and fails with
/// EALREADY.
async fn rest() {
    settle().await
}

/// Waits until `ring` has a completion to reap and has come to rest. The
/// completion stays in the ring.
async fn completed(ring: &IoUring) {
    // Tokio has a newer name for this, and the simulation only this one.
    #[allow(deprecated)]
    let ready = AsyncFd::with_interest(ring.as_raw_fd(), Interest::READABLE).unwrap();
    let _ = ready.readable().await.unwrap();
    rest().await
}

/// Submits what is queued, and waits for as many completions as the ring
/// took entries. Notes both for `what`.
async fn submit(t: &mut Transcript, ring: &mut IoUring, what: &str) {
    let submitted = ring.submit();
    let taken = *submitted.as_ref().unwrap_or(&0);
    t.note(&format!("submit {what}"), submitted);
    t.note(what, completions(ring, taken).await);
}

/// Pushes `entries`, whose `user_data` counts up from one, and submits
/// them. Notes how each step went for `what`: a ring can refuse an entry
/// when it is pushed, when it is submitted, and in its completion.
async fn batch(t: &mut Transcript, ring: &mut IoUring, what: &str, entries: &[squeue::Entry]) {
    let pushes: Vec<_> = entries.iter().map(|entry| push(ring, entry)).collect();
    t.note(&format!("push {what}"), pushes);
    submit(t, ring, what).await
}

/// A cancel of an operation that the ring never had fails with ENOENT,
/// and has by the time `submit` returns: its completion is in the queue
/// then.
async fn a_cancel_of_what_never_was(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    push(&mut ring, &cancel(NOBODY).user_data(1)).unwrap();
    t.note("submit", ring.submit());
    let mut queue = ring.completion();
    queue.sync();
    let there: Vec<_> = queue.map(|done| Ret(done.result())).collect();
    t.note("completions when submit returns", there);
}

/// A cancel that runs as the ring takes it in is not among the operations
/// it looks through: one that names its own `user_data` finds nothing.
async fn a_cancel_of_itself(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    t.note("cancel", alone(&mut ring, cancel(1).user_data(1)).await);
}

/// A cancel that the ring runs off the submit is under way itself while
/// it looks through the operations of the ring: one that names its own
/// `user_data` finds itself, and fails with EALREADY.
async fn an_async_cancel_of_itself(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let cancel = cancel(1).flags(Flags::ASYNC).user_data(1);
    t.note("cancel", alone(&mut ring, cancel).await);
}

/// An operation that was reaped is gone: a cancel of it finds nothing,
/// and what it wrote stays.
async fn a_cancel_of_what_was_reaped(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let write = write(&file, b"hello", 0).user_data(1);
    t.note("write", alone(&mut ring, write).await);
    rest().await;
    t.note("cancel", alone(&mut ring, cancel(1).user_data(2)).await);
    t.note("the file", held(t));
}

/// A cancel looks through what the ring has when it gets to the cancel:
/// ahead of its target in one submit it finds nothing, and the target
/// runs.
async fn a_cancel_ahead_of_its_target(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let entries = [
        cancel(2).user_data(1),
        write(&file, b"hello", 0).user_data(2),
    ];
    t.note("cancel and write", results(&mut ring, &entries).await);
    t.note("the file", held(t));
}

/// What has completed is past cancelling, reaped or not: the cancel finds
/// nothing, and the write stands.
async fn a_cancel_of_what_waits_to_be_reaped(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    push(&mut ring, &write(&file, b"hello", 0).user_data(1)).unwrap();
    t.note("submit the write", ring.submit());
    completed(&ring).await;
    push(&mut ring, &cancel(1).user_data(2)).unwrap();
    t.note("submit the cancel", ring.submit());
    t.note("write and cancel", completions(&mut ring, 2).await);
    t.note("the file", held(t));
}

/// An operation that fails as the ring takes it in has completed by then:
/// a cancel behind it in the same submit finds nothing.
async fn a_cancel_of_what_failed_at_once(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let entries = [doomed().user_data(1), cancel(1).user_data(2)];
    t.note("write and cancel", results(&mut ring, &entries).await);
}

/// A cancel has completed by the time the ring looks at the entry behind
/// it, so a cancel of a cancel finds nothing.
async fn a_cancel_of_a_cancel(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let entries = [cancel(NOBODY).user_data(1), cancel(1).user_data(2)];
    t.note("cancels", results(&mut ring, &entries).await);
}

/// A cancel looks through its own ring alone: on another ring it finds
/// nothing of the write. The kernel finds nothing on the ring of the
/// write either, as a write that has completed is past cancelling. So
/// this tells the rings apart only for a cancel that finds what waits to
/// be reaped, as the one of the simulation does.
async fn a_cancel_on_another_ring(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let mut other = IoUring::new(4).unwrap();
    push(&mut ring, &write(&file, b"hello", 0).user_data(1)).unwrap();
    t.note("submit the write", ring.submit());
    completed(&ring).await;
    let cancel = cancel(1).user_data(2);
    t.note("cancel on the other ring", alone(&mut other, cancel).await);
    t.note("write", completions(&mut ring, 1).await);
    t.note("the file", held(t));
}

/// A cancel that finds nothing has failed, which cuts a link: the write
/// that is linked behind it is cancelled.
async fn a_cancel_that_heads_a_link(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let entries = [
        cancel(NOBODY).flags(Flags::IO_LINK).user_data(1),
        write(&file, b"hello", 0).user_data(2),
    ];
    batch(t, &mut ring, "cancel and write", &entries).await;
    t.note("the file", held(t));
}

/// ASYNC has the ring run an operation off the submit. Each comes to what
/// it would have without.
async fn async_changes_no_result(t: &mut Transcript) {
    let file = file(t, b"hello");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 5];
    let entries = [
        read(&file, &mut buf).flags(Flags::ASYNC).user_data(1),
        write(&file, b"world", 5).flags(Flags::ASYNC).user_data(2),
        fsync(&file).flags(Flags::ASYNC).user_data(3),
        cancel(NOBODY).flags(Flags::ASYNC).user_data(4),
    ];
    batch(t, &mut ring, "read, write, fsync and cancel", &entries).await;
    t.note("what was read", Bytes(buf));
    t.note("the file", held(t));
}

/// A chain of one entry, and a drain with nothing ahead of it, run like
/// an entry with no flags.
async fn a_flag_on_an_entry_alone(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let link = write(&file, b"a", 0).flags(Flags::IO_LINK);
    batch(t, &mut ring, "a link of one", &[link.user_data(1)]).await;
    let hard = write(&file, b"b", 1).flags(Flags::IO_HARDLINK);
    batch(t, &mut ring, "a hard link of one", &[hard.user_data(1)]).await;
    let drain = write(&file, b"c", 2).flags(Flags::IO_DRAIN);
    batch(t, &mut ring, "a drain", &[drain.user_data(1)]).await;
    t.note("the file", held(t));
}

/// A link starts an operation when the one before it has completed: the
/// read at the end of this chain sees what its head wrote.
async fn a_link_runs_in_order(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 5];
    let entries = [
        write(&file, b"hello", 0).flags(Flags::IO_LINK).user_data(1),
        fsync(&file).flags(Flags::IO_LINK).user_data(2),
        read(&file, &mut buf).user_data(3),
    ];
    batch(t, &mut ring, "write, fsync and read", &entries).await;
    t.note("what was read", Bytes(buf));
}

/// The completions of a chain are in the order of the chain, as each of
/// its operations starts when the one before it has completed. The fsync
/// behind the last link is the end of this chain: what is not linked
/// completes in an order of the ring's.
async fn a_link_completes_in_order(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(8).unwrap();
    for at in 0..4 {
        let link = write(&file, b"x", at).flags(Flags::IO_LINK);
        push(&mut ring, &link.user_data(at + 1)).unwrap();
    }
    push(&mut ring, &fsync(&file).user_data(5)).unwrap();
    t.note("submit", ring.submit());
    let reaped = reap(&mut ring, 5).await;
    let order: Vec<_> = reaped.iter().map(cqueue::Entry::user_data).collect();
    t.note("completed in the order", order);
}

/// A failure cuts a link. What the chain ran before it stands, the rest
/// of the chain is cancelled, and what is behind the chain runs.
async fn a_failure_cuts_a_link(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(8).unwrap();
    let entries = [
        write(&file, b"hello", 0).flags(Flags::IO_LINK).user_data(1),
        doomed().flags(Flags::IO_LINK).user_data(2),
        write(&file, b"HELLO", 0).flags(Flags::IO_LINK).user_data(3),
        fsync(&file).user_data(4),
        write(&file, b"world", 5).user_data(5),
    ];
    let what = "write, failure, write, fsync and write";
    batch(t, &mut ring, what, &entries).await;
    t.note("the file", held(t));
}

/// A read that comes up short is a failure to a link, though it completes
/// with the bytes it read: the write that is linked behind it is
/// cancelled.
async fn a_short_read_cuts_a_link(t: &mut Transcript) {
    let file = file(t, b"hello");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 16];
    let entries = [
        read(&file, &mut buf).flags(Flags::IO_LINK).user_data(1),
        write(&file, b"HELLO", 0).user_data(2),
    ];
    batch(t, &mut ring, "read and write", &entries).await;
    t.note("what was read", Bytes(&buf[..5]));
    t.note("the file", held(t));
}

/// A chain ends with the submit it is in: the first entry of the next
/// submit is not linked to the last of this one, whose failure leaves it
/// alone.
async fn a_link_ends_with_its_submit(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    push(&mut ring, &doomed().flags(Flags::IO_LINK).user_data(1)).unwrap();
    t.note("submit the failure", ring.submit());
    push(&mut ring, &write(&file, b"hello", 0).user_data(2)).unwrap();
    t.note("submit the write", ring.submit());
    t.note("failure and write", completions(&mut ring, 2).await);
    t.note("the file", held(t));
}

/// A failure does not cut a hard link: the chain goes on behind it, in
/// order.
async fn a_hard_link_outlasts_a_failure(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 5];
    let write = write(&file, b"hello", 0).flags(Flags::IO_HARDLINK);
    let entries = [
        doomed().flags(Flags::IO_HARDLINK).user_data(1),
        write.user_data(2),
        read(&file, &mut buf).user_data(3),
    ];
    batch(t, &mut ring, "failure, write and read", &entries).await;
    t.note("what was read", Bytes(buf));
}

/// A drain starts when all that was submitted before it has completed:
/// this read sees the write ahead of it, which it may miss without the
/// flag.
async fn a_drain_waits_for_what_came_before(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 5];
    let entries = [
        write(&file, b"hello", 0).user_data(1),
        read(&file, &mut buf).flags(Flags::IO_DRAIN).user_data(2),
    ];
    batch(t, &mut ring, "write and read", &entries).await;
    t.note("what was read", Bytes(buf));
}

/// `Entry::flags` adds to the flags that an entry has. The head of this
/// chain is still linked after it was also made ASYNC, so its failure
/// cancels the write behind it.
async fn flags_add_up(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let head = doomed().flags(Flags::IO_LINK).flags(Flags::ASYNC);
    let entries = [head.user_data(1), write(&file, b"hello", 0).user_data(2)];
    batch(t, &mut ring, "failure and write", &entries).await;
    t.note("the file", held(t));
}

/// Flags that are set together all hold. As a drain, this read waits for
/// the write ahead of it. As the head of a chain, it has the fsync behind
/// it cancelled when it comes up short.
async fn flags_set_together(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 16];
    let mut flags = Flags::empty();
    flags |= Flags::IO_DRAIN;
    let read = read(&file, &mut buf).flags(flags | Flags::IO_LINK);
    let entries = [
        write(&file, b"hello", 0).user_data(1),
        read.user_data(2),
        fsync(&file).user_data(3),
    ];
    batch(t, &mut ring, "write, read and fsync", &entries).await;
    t.note("what was read", Bytes(&buf[..5]));
}

/// FIXED_FILE makes the descriptor of an entry an index into the files
/// that are registered with the ring. With none registered, the read
/// fails with EBADF.
async fn a_fixed_file_with_none_registered(t: &mut Transcript) {
    let file = file(t, b"hello");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 5];
    let read = read(&file, &mut buf).flags(Flags::FIXED_FILE);
    batch(t, &mut ring, "read", &[read.user_data(1)]).await;
    t.note("the buffer", Bytes(buf));
}

/// BUFFER_SELECT has the ring pick the buffer of a read from those it was
/// provided with. With none provided, the read fails with ENOBUFS.
async fn a_selected_buffer_with_none_provided(t: &mut Transcript) {
    let file = file(t, b"hello");
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 5];
    let read = read(&file, &mut buf).flags(Flags::BUFFER_SELECT);
    batch(t, &mut ring, "read", &[read.user_data(1)]).await;
    t.note("the buffer", Bytes(buf));
}

/// An fsync has no buffer to pick, so the ring refuses the entry as it
/// takes it in. That completes it with EOPNOTSUPP and ends the submit:
/// the entry behind it stays queued for the next one.
async fn a_refused_entry_ends_its_submit(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let entries = [
        fsync(&file).flags(Flags::BUFFER_SELECT).user_data(1),
        write(&file, b"hello", 0).user_data(2),
    ];
    batch(t, &mut ring, "fsync and write", &entries).await;
    t.note("left in the queue", ring.submission().len());
    submit(t, &mut ring, "what was left").await;
    t.note("the file", held(t));
}

/// An entry that the ring refuses fails the chain it is in, from the
/// head: the write that is linked ahead of it is cancelled, and never
/// starts.
async fn a_refused_entry_fails_its_chain(t: &mut Transcript) {
    let file = file(t, b"");
    let mut ring = IoUring::new(4).unwrap();
    let entries = [
        write(&file, b"hello", 0).flags(Flags::IO_LINK).user_data(1),
        fsync(&file).flags(Flags::BUFFER_SELECT).user_data(2),
    ];
    batch(t, &mut ring, "write and fsync", &entries).await;
    t.note("the file", held(t));
}

cases!(
    a_cancel_of_what_never_was,
    a_cancel_of_itself,
    an_async_cancel_of_itself,
    a_cancel_of_what_was_reaped,
    a_cancel_ahead_of_its_target,
    a_cancel_of_what_waits_to_be_reaped,
    a_cancel_of_what_failed_at_once,
    a_cancel_of_a_cancel,
    a_cancel_on_another_ring,
    a_cancel_that_heads_a_link,
    async_changes_no_result,
    a_flag_on_an_entry_alone,
    a_link_runs_in_order,
    a_link_completes_in_order,
    a_failure_cuts_a_link,
    a_short_read_cuts_a_link,
    a_link_ends_with_its_submit,
    a_hard_link_outlasts_a_failure,
    a_drain_waits_for_what_came_before,
    flags_add_up,
    flags_set_together,
    a_fixed_file_with_none_registered,
    a_selected_buffer_with_none_provided,
    a_refused_entry_ends_its_submit,
    a_refused_entry_fails_its_chain,
);
