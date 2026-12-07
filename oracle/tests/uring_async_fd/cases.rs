use super::io_uring::{cqueue, opcode, squeue, types, IoUring};
use super::*;
use std::io;
use std::os::fd::AsRawFd;
use std::ptr;
use std::task::Poll;
use tokio::io::Interest;
use tokio_test::task;

/// Puts `ring` behind an `AsyncFd` with an interest in reading and in
/// writing, which is how a task waits for a ring.
// Tokio has a newer name for this, and the simulation only this one.
#[allow(deprecated)]
fn watch<T: AsRawFd>(ring: T) -> io::Result<AsyncFd<T>> {
    AsyncFd::new(ring)
}

/// Puts `ring` behind an `AsyncFd` with this `interest`.
// Tokio has a newer name for this, and the simulation only this one.
#[allow(deprecated)]
fn watch_for<T: AsRawFd>(ring: T, interest: Interest) -> io::Result<AsyncFd<T>> {
    AsyncFd::with_interest(ring, interest)
}

/// A ring of four entries behind an `AsyncFd`.
fn watched() -> AsyncFd<IoUring> {
    watch(IoUring::new(4).unwrap()).unwrap()
}

/// An empty file to write to.
fn file(t: &Transcript) -> std_fs::File {
    let mut options = std_fs::OpenOptions::new();
    options.read(true).write(true).create(true);
    options.open(t.path("file")).unwrap()
}

/// A write of `bytes` to `file`, at `offset`.
fn write(file: &std_fs::File, bytes: &'static [u8], offset: u64) -> squeue::Entry {
    let fd = types::Fd(file.as_raw_fd());
    let write = opcode::Write::new(fd, bytes.as_ptr(), bytes.len() as u32);
    write.offset(offset).build()
}

/// An entry that the kernel fails as it takes it, with EBADF: a read of
/// nothing, from a descriptor that is not open. Its completion is in the
/// ring when `submit` returns, and the ring tells of it once. An entry
/// for a file may complete on a thread of the kernel, and the ring then
/// tells of it a second time, with nothing new to take.
fn failing() -> squeue::Entry {
    opcode::Read::new(types::Fd(-1), ptr::null_mut(), 0).build()
}

/// Pushes `entry`, whose buffer the caller keeps alive, and in place,
/// until the entry has completed.
fn push(ring: &IoUring, entry: squeue::Entry) {
    // SAFETY: no other handle on the submissions of the ring is alive, and
    // the caller keeps the buffer of the entry.
    unsafe { ring.submission_shared().push(&entry).unwrap() };
}

/// Pushes `entries`, as [`push`] does, and submits them.
fn submit(ring: &IoUring, entries: impl IntoIterator<Item = squeue::Entry>) -> io::Result<usize> {
    entries.into_iter().for_each(|entry| push(ring, entry));
    ring.submit()
}

/// Submits `entries`, as [`submit`] does, and returns once their
/// completions are in the ring. A simulation returns at once.
fn submit_wait<const N: usize>(ring: &IoUring, entries: [squeue::Entry; N]) -> io::Result<usize> {
    entries.into_iter().for_each(|entry| push(ring, entry));
    ring.submit_and_wait(N)
}

/// Submits a [`failing`] entry.
fn fail(ring: &AsyncFd<IoUring>) -> io::Result<usize> {
    submit(ring.get_ref(), [failing()])
}

/// Takes every completion that is in the ring.
fn drain(ring: &IoUring) -> Vec<cqueue::Entry> {
    // SAFETY: no other handle on the completions of the ring is alive.
    let mut completions = unsafe { ring.completion_shared() };
    completions.sync();
    completions.collect()
}

/// What `completions` came to, in the order of their `user_data`, and of
/// their results where that is the same: a ring completes what is under
/// way at once in an order of its own.
fn came_to(completions: impl IntoIterator<Item = cqueue::Entry>) -> Vec<Ret> {
    let results = completions.into_iter();
    let results = results.map(|done| (done.user_data(), done.result()));
    let mut results: Vec<_> = results.collect();
    results.sort();
    results.into_iter().map(|(_, result)| Ret(result)).collect()
}

/// A turn of a task that works a ring: it waits until the ring is
/// readable, takes every completion that is there, and clears the
/// readiness.
async fn turn(ring: &AsyncFd<IoUring>) -> Vec<cqueue::Entry> {
    let mut guard = ring.readable().await.unwrap();
    let reaped = drain(ring.get_ref());
    guard.clear_ready();
    reaped
}

/// Takes turns until `count` completions are in, however many each turn
/// brings. Returns what they came to.
async fn work(ring: &AsyncFd<IoUring>, count: usize) -> Vec<Ret> {
    let mut reaped = Vec::new();
    while reaped.len() < count {
        reaped.extend(turn(ring).await);
    }
    came_to(reaped)
}

/// How a wait for a ring went, without the guard that it came to.
fn seen<G>(waited: Poll<io::Result<G>>) -> Poll<io::Result<()>> {
    waited.map(|ready| ready.map(|_guard| ()))
}

/// Waits until `ring` is readable, however long that takes. The readiness
/// stays as it is.
async fn readable<T: AsRawFd>(ring: &AsyncFd<T>) -> io::Result<()> {
    ring.readable().await.map(|_guard| ())
}

/// Whether `ring` is readable, going by a wait for as long as a case has
/// patience. The readiness stays as it is.
async fn readable_soon<T: AsRawFd>(ring: &AsyncFd<T>) -> Poll<io::Result<()>> {
    seen(soon(ring.readable()).await)
}

/// Waits as [`readable_soon`] does, and clears the readiness that it
/// finds without a look at the ring.
async fn clear_soon<T: AsRawFd>(ring: &AsyncFd<T>) -> Poll<io::Result<()>> {
    let waited = soon(ring.readable()).await;
    waited.map(|ready| ready.map(|mut guard| guard.clear_ready()))
}

/// A ring that was given nothing completes nothing, and a wait for it to
/// be readable goes on.
async fn an_idle_ring_is_not_readable(t: &mut Transcript) {
    let ring = watched();
    t.note("readable", readable_soon(&ring).await);
}

/// A push starts nothing, so it completes nothing: the ring is not
/// readable for an entry until the entry is submitted.
async fn a_ring_is_not_readable_before_the_submit(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    push(ring.get_ref(), write(&file, b"hello", 0));
    t.note("readable, with a write pushed", readable_soon(&ring).await);
    t.note("submit", ring.get_ref().submit());
    t.note("the completion", work(&ring, 1).await);
}

/// A ring is readable once a completion is in it: that ends the wait of
/// a task.
async fn a_completion_makes_the_ring_readable(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let write = write(&file, b"hello", 0);
    t.note("submit a write", submit(ring.get_ref(), [write]));
    t.note("readable", readable(&ring).await);
    t.note("the completion", came_to(drain(ring.get_ref())));
    t.note("the file", std_fs::read(t.path("file")).map(Bytes));
}

/// Whatever completes makes the ring readable: a transfer, an fsync, a
/// cancel that finds nothing to cancel, an entry that fails.
async fn every_kind_of_completion_makes_the_ring_readable(t: &mut Transcript) {
    let file = file(t);
    let fd = types::Fd(file.as_raw_fd());
    let ring = watched();
    let mut buf = [b'.'; 5];
    let kinds = [
        ("a write", write(&file, b"hello", 0)),
        ("a read", opcode::Read::new(fd, buf.as_mut_ptr(), 5).build()),
        ("an fsync", opcode::Fsync::new(fd).build()),
        ("a cancel of nothing", opcode::AsyncCancel::new(7).build()),
        ("a read of no descriptor", failing()),
    ];
    for (kind, entry) in kinds {
        submit(ring.get_ref(), [entry]).unwrap();
        t.note(kind, work(&ring, 1).await);
    }
    t.note("what was read", Bytes(buf));
}

/// A completion that was in the ring before anything waited for the ring
/// makes it readable as soon as it is behind an `AsyncFd`.
async fn a_completion_from_before_the_async_fd_is_not_lost(t: &mut Transcript) {
    let file = file(t);
    let ring = IoUring::new(4).unwrap();
    let waited = submit_wait(&ring, [write(&file, b"hello", 0)]);
    t.note("submit a write, and wait for its completion", waited);
    // The wait is over at once in a simulation, whose disk may take its
    // time.
    settle().await;
    let ring = watch(ring).unwrap();
    t.note("readable", readable_soon(&ring).await);
    t.note("the completion", came_to(drain(ring.get_ref())));
}

/// A completion wakes every task that waits for the ring, as nothing
/// before it does, and each of them finds the ring readable.
async fn a_completion_wakes_every_task_that_waits(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let mut waiting = [task::spawn(ring.readable()), task::spawn(ring.readable())];
    let polled = waiting.each_mut().map(|task| seen(task.poll()));
    t.note("readable, with nothing submitted", polled);
    settle().await;
    t.note("woken", waiting.each_ref().map(|task| task.is_woken()));
    let write = write(&file, b"hello", 0);
    t.note("submit a write", submit(ring.get_ref(), [write]));
    t.note("readable, to a third wait", readable(&ring).await);
    t.note("woken then", waiting.each_ref().map(|task| task.is_woken()));
    let polled = waiting.each_mut().map(|task| seen(task.poll()));
    t.note("readable, to the two", polled);
    t.note("the completion", came_to(drain(ring.get_ref())));
}

/// A ring that a task drained and then cleared is not readable until the
/// next completion comes, time after time.
async fn a_ring_drained_and_cleared_waits_for_the_next_completion(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let writes = [
        ("a write of one byte", &b"a"[..]),
        ("then of two", b"to"),
        ("then of three", b"the"),
    ];
    for (label, bytes) in writes {
        submit(ring.get_ref(), [write(&file, bytes, 0)]).unwrap();
        t.note(label, work(&ring, 1).await);
        t.note("readable, drained and cleared", readable_soon(&ring).await);
    }
}

/// A task that takes turns gets every completion, however the ring spreads
/// them over its turns: none is lost between a drain and the clear.
async fn turn_after_turn_brings_every_completion(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let words = [&b"aa"[..], b"bb", b"cc", b"dd", b"ee", b"ff"];
    let write = |n: usize| write(&file, words[n], 2 * n as u64).user_data(n as u64);
    let first = submit(ring.get_ref(), (0..3).map(write));
    t.note("submit three writes", first);
    t.note("and three more", submit(ring.get_ref(), (3..6).map(write)));
    t.note("the completions", work(&ring, 6).await);
    t.note("readable", readable_soon(&ring).await);
    t.note("the file", std_fs::read(t.path("file")).map(Bytes));
}

/// A task that waits for a ring takes its turns while another submits:
/// each completion ends a wait of its own.
async fn a_task_takes_turns_while_another_submits(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let submits = async {
        for (bytes, at) in [(&b"a"[..], 0), (b"to", 1), (b"the", 3)] {
            submit(ring.get_ref(), [write(&file, bytes, at)]).unwrap();
            settle().await;
        }
    };
    let (reaped, ()) = tokio::join!(work(&ring, 3), submits);
    t.note("the completions", reaped);
    t.note("readable", readable_soon(&ring).await);
    t.note("the file", std_fs::read(t.path("file")).map(Bytes));
}

/// A wait for a ring that Tokio holds no readiness for is not over at its
/// first poll: Tokio hears of a completion at a turn of its reactor. So a
/// task that works a ring gives way at every round, however soon its
/// completions come.
async fn a_wait_for_a_ring_gives_way_to_the_runtime(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let mut rounds = task::spawn(async {
        let mut reaped = Vec::new();
        for _ in 0..3 {
            submit(ring.get_ref(), [write(&file, b"x", 0)]).unwrap();
            reaped.extend(work(&ring, 1).await);
        }
        reaped
    });
    let once = rounds.poll();
    t.note("three rounds of a write, polled once", &once);
    let reaped = match once {
        Poll::Ready(reaped) => reaped,
        Poll::Pending => rounds.await,
    };
    t.note("the writes, in the end", reaped);
}

/// Writes a byte through `ring` and takes turns until its completion is
/// in, on and on.
async fn keep_writing(ring: &AsyncFd<IoUring>, file: &std_fs::File) {
    loop {
        submit(ring.get_ref(), [write(file, b"x", 0)]).unwrap();
        work(ring, 1).await;
    }
}

/// Beside a task that keeps its ring busy, time passes and others get
/// their turn: each of its waits for the ring gives way to the runtime.
async fn a_task_that_keeps_its_ring_busy_gives_way(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let busy = soon(keep_writing(&ring, &file)).await;
    t.note("a task that writes on and on, after a while", busy);
    t.note("the write that it left", work(&ring, 1).await);
}

/// A ring that was not cleared stays readable: a task that took one
/// completion and left the rest finds it readable at once.
async fn a_ring_half_drained_is_still_readable(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let (one, three) = (write(&file, b"one", 0), write(&file, b"three", 3));
    let writes = [one.user_data(1), three.user_data(2)];
    let waited = submit_wait(ring.get_ref(), writes);
    t.note("submit two writes, and wait for their completions", waited);
    t.note("readable", readable(&ring).await);
    let first = {
        // SAFETY: no other handle on the completions of the ring is alive.
        let mut completions = unsafe { ring.get_ref().completion_shared() };
        completions.sync();
        completions.next()
    };
    t.note("one completion is taken", first.is_some());
    t.note("readable, with the other left", readable_soon(&ring).await);
    let rest = turn(&ring).await;
    t.note("completions left for a turn", rest.len());
    let both = came_to(first.into_iter().chain(rest));
    t.note("what the two came to", both);
    t.note("readable then", readable_soon(&ring).await);
}

/// A guard clears the readiness that it saw, and no more: a completion
/// that Tokio heard of after the guard keeps the ring readable through
/// the clear. So a task that drains and then clears loses nothing.
async fn a_guard_clears_only_the_readiness_that_it_saw(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    submit(ring.get_ref(), [write(&file, b"one", 0)]).unwrap();
    let mut guard = ring.readable().await.unwrap();
    t.note("the first completion", came_to(drain(ring.get_ref())));
    let waited = submit_wait(ring.get_ref(), [write(&file, b"three", 0)]);
    t.note("submit a second write, and wait for its completion", waited);
    // Tokio hears of the completion while the case waits.
    settle().await;
    guard.clear_ready();
    let readable = readable_soon(&ring).await;
    t.note("readable, after the clear of the first guard", readable);
    t.note("the second completion", work(&ring, 1).await);
    t.note("readable then", readable_soon(&ring).await);
}

/// Readiness stays until a guard clears it: a ring that was drained and
/// not cleared is still readable, with nothing in it.
async fn a_ring_stays_readable_until_it_is_cleared(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let write = write(&file, b"hello", 0);
    t.note("submit a write", submit(ring.get_ref(), [write]));
    t.note("readable", readable(&ring).await);
    t.note("the completion", came_to(drain(ring.get_ref())));
    t.note("readable, with the ring drained", clear_soon(&ring).await);
    t.note("readable, once that is cleared", readable_soon(&ring).await);
}

/// Readiness is news of a completion, not a count of what the ring holds:
/// once it is cleared, the ring is not readable for a completion that was
/// left in it, only for the next one.
async fn a_cleared_ring_is_not_readable_for_what_was_left_in_it(t: &mut Transcript) {
    let ring = watched();
    // The ring tells of this entry once, as it would not of one for a file.
    t.note("submit an entry that fails", fail(&ring));
    t.note("readable, and cleared", clear_soon(&ring).await);
    let readable = readable_soon(&ring).await;
    t.note("readable, with the completion left", readable);
    t.note("submit another", fail(&ring));
    t.note("readable then", readable_soon(&ring).await);
    t.note("the completions", work(&ring, 2).await);
}

/// A completion queue that is full takes no more: what completes then is
/// held back in the kernel until the ring is entered again, and the ring
/// is not readable for it. A submit of nothing brings it over.
async fn a_ring_is_not_readable_for_completions_held_back(t: &mut Transcript) {
    let ring = watch(IoUring::new(1).unwrap()).unwrap();
    let room = ring.get_ref().params().cq_entries();
    t.note("room for completions", room);
    let submits = [(); 3].map(|()| fail(&ring));
    t.note("three submits of an entry that fails", submits);
    // A simulation may take its time to fail an entry.
    settle().await;
    t.note("a turn", came_to(turn(&ring).await));
    let readable = readable_soon(&ring).await;
    t.note("readable, with a completion held back", readable);
    t.note("a submit of nothing", ring.get_ref().submit());
    t.note("readable then", readable_soon(&ring).await);
    t.note("the completion", came_to(drain(ring.get_ref())));
}

/// `get_ref` is the ring that the `AsyncFd` was made of, and the
/// descriptor of the `AsyncFd` is that of the ring.
async fn get_ref_is_the_ring(t: &mut Transcript) {
    let file = file(t);
    let ring = IoUring::new(8).unwrap();
    let fd = ring.as_raw_fd();
    let ring = watch(ring).unwrap();
    let same = (ring.get_ref().as_raw_fd() == fd, ring.as_raw_fd() == fd);
    t.note("get_ref and the AsyncFd have its descriptor", same);
    let params = ring.get_ref().params();
    let entries = (params.sq_entries(), params.cq_entries());
    t.note("entries, for submissions and for completions", entries);
    let write = write(&file, b"hello", 0);
    t.note("submit a write through it", submit(ring.get_ref(), [write]));
    t.note("the completion", work(&ring, 1).await);
}

/// `get_mut` is the ring too, for a task that has the `AsyncFd` to
/// itself: it pushes and reaps through the handles that share nothing.
async fn get_mut_is_the_ring_to_work_alone(t: &mut Transcript) {
    let file = file(t);
    let mut ring = watched();
    let entry = write(&file, b"hello", 0);
    // SAFETY: the bytes of the entry are a constant.
    let pushed = unsafe { ring.get_mut().submission().push(&entry) };
    t.note("push", pushed.is_ok());
    t.note("submit", ring.get_mut().submit());
    t.note("readable", readable(&ring).await);
    let mut completions = ring.get_mut().completion();
    completions.sync();
    t.note("the completion", came_to(completions));
}

/// `into_inner` gives the ring back with all that it holds, and free to
/// go behind an `AsyncFd` again: a completion that nobody took is there
/// for that one to tell of.
async fn into_inner_gives_the_ring_back(t: &mut Transcript) {
    let file = file(t);
    let ring = watched();
    let write = write(&file, b"hello", 0);
    t.note("submit a write", submit(ring.get_ref(), [write]));
    t.note("readable", readable(&ring).await);
    let ring = ring.into_inner();
    t.note("entries of the ring", ring.params().sq_entries());
    let ring = watch(ring);
    t.note("behind an AsyncFd again", ring.as_ref().map(|_ring| ()));
    let ring = ring.unwrap();
    t.note("readable, to that one", readable_soon(&ring).await);
    t.note("the completion", came_to(drain(ring.get_ref())));
}

/// An `AsyncFd` may be of the descriptor of a ring alone. The ring is
/// then its owner's to work, and stays as it is when the `AsyncFd` is
/// dropped: another can take its place.
async fn an_async_fd_of_the_descriptor_alone(t: &mut Transcript) {
    let file = file(t);
    let mut ring = IoUring::new(4).unwrap();
    let fd = ring.as_raw_fd();
    let ready = watch(fd).unwrap();
    t.note("get_ref is the descriptor", *ready.get_ref() == fd);
    submit(&ring, [write(&file, b"one", 0)]).unwrap();
    let mut guard = ready.readable().await.unwrap();
    let mut completions = ring.completion();
    completions.sync();
    t.note("the completion", came_to(completions));
    guard.clear_ready();
    t.note("into_inner is the descriptor", ready.into_inner() == fd);
    submit(&ring, [write(&file, b"three", 0)]).unwrap();
    let ready = watch(fd).unwrap();
    t.note("readable, behind another AsyncFd", readable(&ready).await);
    t.note("the completion of a second write", came_to(drain(&ring)));
}

/// A ring is behind one `AsyncFd` at a time: Tokio takes a descriptor in
/// once. When that `AsyncFd` is dropped, another can be made.
async fn a_second_async_fd_of_one_ring(t: &mut Transcript) {
    let ring = IoUring::new(4).unwrap();
    let first = watch(ring.as_raw_fd());
    t.note("an AsyncFd of the ring", first.as_ref().map(|_ready| ()));
    let second = watch(ring.as_raw_fd());
    t.note("a second, beside it", second.as_ref().map(|_ready| ()));
    drop((first, second));
    let third = watch(ring.as_raw_fd());
    t.note("another, with those dropped", third.map(|_ready| ()));
}

/// Only what can be polled goes behind an `AsyncFd`. A file and a
/// directory cannot, and no descriptor at all is a bad one.
async fn an_async_fd_of_what_is_no_ring(t: &mut Transcript) {
    let file = file(t);
    let dir = std_fs::File::open(t.root()).unwrap();
    let of = |fd| watch(fd).map(|_ready| ());
    t.note("of a file", of(file.as_raw_fd()));
    t.note("of a directory", of(dir.as_raw_fd()));
    t.note("of no descriptor", of(-1));
}

/// An `AsyncFd` tells of what it was made with an interest in. One with
/// an interest in writing alone never finds its ring readable, whatever
/// the ring holds.
async fn an_interest_in_writing_alone_is_never_readable(t: &mut Transcript) {
    let ring = watch_for(IoUring::new(4).unwrap(), Interest::WRITABLE).unwrap();
    t.note("submit an entry that fails", fail(&ring));
    t.note("readable", readable_soon(&ring).await);
    t.note("the completion", came_to(drain(ring.get_ref())));
}

/// An interest in reading is all that waiting for a ring takes.
async fn an_interest_in_reading_is_enough(t: &mut Transcript) {
    let file = file(t);
    let ring = watch_for(IoUring::new(4).unwrap(), Interest::READABLE).unwrap();
    let idle = readable_soon(&ring).await;
    t.note("readable, with nothing submitted", idle);
    let write = write(&file, b"hello", 0);
    t.note("submit a write", submit(ring.get_ref(), [write]));
    t.note("the completion", work(&ring, 1).await);
    t.note("readable then", readable_soon(&ring).await);
}

/// A ring is readable for its own completions: those of another ring are
/// nothing to it.
async fn a_ring_is_readable_for_its_own_completions_only(t: &mut Transcript) {
    let (one, other) = (watched(), watched());
    t.note("submit to one an entry that fails", fail(&one));
    t.note("one is readable", readable_soon(&one).await);
    t.note("the other", readable_soon(&other).await);
    t.note("the completion of one", came_to(drain(one.get_ref())));
    t.note("completions of the other", drain(other.get_ref()).len());
}

cases!(
    an_idle_ring_is_not_readable,
    a_ring_is_not_readable_before_the_submit,
    a_completion_makes_the_ring_readable,
    every_kind_of_completion_makes_the_ring_readable,
    a_completion_from_before_the_async_fd_is_not_lost,
    a_completion_wakes_every_task_that_waits,
    a_ring_drained_and_cleared_waits_for_the_next_completion,
    turn_after_turn_brings_every_completion,
    a_task_takes_turns_while_another_submits,
    a_wait_for_a_ring_gives_way_to_the_runtime,
    a_task_that_keeps_its_ring_busy_gives_way,
    a_ring_half_drained_is_still_readable,
    a_guard_clears_only_the_readiness_that_it_saw,
    a_ring_stays_readable_until_it_is_cleared,
    a_cleared_ring_is_not_readable_for_what_was_left_in_it,
    a_ring_is_not_readable_for_completions_held_back,
    get_ref_is_the_ring,
    get_mut_is_the_ring_to_work_alone,
    into_inner_gives_the_ring_back,
    an_async_fd_of_the_descriptor_alone,
    a_second_async_fd_of_one_ring,
    an_async_fd_of_what_is_no_ring,
    an_interest_in_writing_alone_is_never_readable,
    an_interest_in_reading_is_enough,
    a_ring_is_readable_for_its_own_completions_only,
);
