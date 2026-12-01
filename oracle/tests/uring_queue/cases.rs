// A handle on a queue of the kernel hands over what it took, or what it
// was given, as it is dropped. One of the simulation has nothing to drop.
#![allow(clippy::drop_non_drop)]

use super::io_uring::{cqueue, opcode, squeue, types, IoUring};
use super::*;
use std::io;
use std::os::fd::AsRawFd;
use std::ptr;

/// An entry that the kernel fails as it takes it, with EBADF: a read of
/// nothing, from a descriptor that is not open. Its completion is in the
/// queue when `submit` returns. That of an entry for a file may not be,
/// nor that of an fsync of such a descriptor: every fsync goes to a worker.
fn failing() -> squeue::Entry {
    opcode::Read::new(types::Fd(-1), ptr::null_mut(), 0).build()
}

/// Pushes a [`failing`] entry with this `user_data`, and says how the push
/// went.
fn push(submissions: &mut squeue::SubmissionQueue<'_>, user_data: u64) -> Result<(), String> {
    let entry = failing().user_data(user_data);
    // SAFETY: the entry points at no memory.
    let pushed = unsafe { submissions.push(&entry) };
    pushed.map_err(|error| error.to_string())
}

/// Queues a [`failing`] entry on `ring` for each of `user_data`.
fn queue(ring: &mut IoUring, user_data: impl IntoIterator<Item = u64>) {
    let mut submissions = ring.submission();
    for user_data in user_data {
        push(&mut submissions, user_data).unwrap();
    }
}

/// How many entries the submission queue holds, whether that is none, and
/// whether it is all it has room for.
fn counts(submissions: &squeue::SubmissionQueue<'_>) -> (usize, bool, bool) {
    let full = submissions.is_full();
    (submissions.len(), submissions.is_empty(), full)
}

/// How many submission entries and how many completion entries `ring`
/// says it has.
fn sizes(ring: &IoUring) -> (u32, u32) {
    let params = ring.params();
    (params.sq_entries(), params.cq_entries())
}

/// How many completions a handle sees, and whether that is none.
fn seen(completions: &cqueue::CompletionQueue<'_>) -> (usize, bool) {
    (completions.len(), completions.is_empty())
}

/// How many completions are in the queue of `ring`.
fn unreaped(ring: &mut IoUring) -> usize {
    let mut completions = ring.completion();
    completions.sync();
    completions.len()
}

/// Takes the completions that are in the queue of `ring`, in the order the
/// queue has them.
fn drain(ring: &mut IoUring) -> Vec<cqueue::Entry> {
    let mut completions = ring.completion();
    completions.sync();
    completions.collect()
}

/// Submits what is queued on `ring`, and waits for `want` completions
/// for as many nanoseconds at the most.
fn wait(ring: &IoUring, want: usize, nanos: u32) -> io::Result<usize> {
    let timeout = types::Timespec::new().nsec(nanos);
    let args = types::SubmitArgs::new().timespec(&timeout);
    ring.submitter().submit_with_args(want, &args)
}

/// The `user_data` of a completion.
fn tag(completion: cqueue::Entry) -> u64 {
    completion.user_data()
}

/// The `user_data` of `completions`, in order: a ring completes what is
/// under way at once in an order of its own.
fn tags(completions: impl IntoIterator<Item = cqueue::Entry>) -> Vec<u64> {
    let mut tags: Vec<_> = completions.into_iter().map(tag).collect();
    tags.sort();
    tags
}

/// The `user_data`, the result and the flags of a completion.
fn parts(completion: &cqueue::Entry) -> (u64, Ret, u32) {
    let result = Ret(completion.result());
    (completion.user_data(), result, completion.flags())
}

/// The [`parts`] of `completions`, in the order of their `user_data`.
fn carried(mut completions: Vec<cqueue::Entry>) -> Vec<(u64, Ret, u32)> {
    completions.sort_by_key(|completion| (completion.user_data(), completion.result()));
    completions.iter().map(parts).collect()
}

/// A ring has the submission entries it was asked for, rounded up to a
/// power of two, and twice as many completion entries: a builder's too.
async fn a_ring_rounds_its_size_up_to_a_power_of_two(t: &mut Transcript) {
    for asked in [1, 2, 3, 4, 5, 8, 100, 1000, 4096, 32768] {
        let ring = IoUring::new(asked);
        t.note(&format!("asked for {asked}"), ring.as_ref().map(sizes));
    }
    let builder = IoUring::builder();
    for asked in [3, 64] {
        let built: io::Result<IoUring> = builder.build(asked);
        let label = format!("a builder, asked for {asked}");
        t.note(&label, built.as_ref().map(sizes));
    }
}

/// A ring needs an entry: none is EINVAL.
async fn a_ring_of_no_entries_is_refused(t: &mut Transcript) {
    t.note("asked for none", IoUring::new(0).as_ref().map(sizes));
    let built: io::Result<IoUring> = IoUring::builder().build(0);
    t.note("of a builder", built.as_ref().map(sizes));
}

/// A ring has 32768 entries at the most: more is EINVAL.
async fn a_ring_past_the_limit_is_refused(t: &mut Transcript) {
    for asked in [32769, 65536, u32::MAX] {
        let ring = IoUring::new(asked);
        t.note(&format!("asked for {asked}"), ring.as_ref().map(sizes));
    }
}

/// A builder sets up a ring whose submission queue a thread of the kernel
/// polls, and one whose completions are polled for.
async fn a_builder_sets_up_polling(t: &mut Transcript) {
    // How long the thread polls before it sleeps, which nothing here
    // waits for.
    let polled: io::Result<IoUring> = IoUring::builder().setup_sqpoll(1).build(4);
    t.note("a thread polling for entries", polled.as_ref().map(sizes));
    let polling: io::Result<IoUring> = IoUring::builder().setup_iopoll().build(4);
    t.note("polling for completions", polling.as_ref().map(sizes));
}

/// The submission queue has room for as many entries as the ring has, and
/// counts the ones it was pushed until they are submitted.
async fn a_submission_queue_counts_its_entries(t: &mut Transcript) {
    let mut ring = IoUring::new(3).unwrap();
    let mut submissions = ring.submission();
    t.note("capacity", submissions.capacity());
    t.note("entries, empty, full", counts(&submissions));
    t.note("a push", push(&mut submissions, 1));
    t.note("after it", counts(&submissions));
    let more = [2, 3, 4].map(|user_data| push(&mut submissions, user_data));
    t.note("three more", more);
    t.note("after them", counts(&submissions));
    drop(submissions);
    t.note("by another handle", counts(&ring.submission()));
    t.note("submit", ring.submit());
    t.note("once submitted", counts(&ring.submission()));
    t.note("what completed", tags(reap(&mut ring, 4).await));
}

/// A push into a full queue fails, and queues nothing. Once what was
/// queued is submitted, there is room again.
async fn a_full_submission_queue_refuses_a_push(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    let mut submissions = ring.submission();
    let pushes = [1, 2, 3].map(|user_data| push(&mut submissions, user_data));
    t.note("pushes", pushes);
    t.note("entries, empty, full", counts(&submissions));
    drop(submissions);
    t.note("submit", ring.submit());
    t.note("a push then", push(&mut ring.submission(), 4));
    t.note("submit again", ring.submit());
    t.note("what completed", tags(reap(&mut ring, 3).await));
}

/// A push starts nothing: an entry is the kernel's once it is submitted.
async fn an_entry_waits_to_be_submitted(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    queue(&mut ring, [1]);
    let completion = soon(reap(&mut ring, 1)).await;
    t.note("a completion", completion.map(tags));
    t.note("entries queued", ring.submission().len());
    t.note("submit", ring.submit());
    let completion = soon(reap(&mut ring, 1)).await;
    t.note("a completion then", completion.map(tags));
}

/// Once submitted, the queue is free for more entries. The completions of
/// them all gather in the completion queue until they are taken.
async fn completions_gather_while_more_is_submitted(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    for round in [[1, 2], [3, 4]] {
        queue(&mut ring, round);
        t.note("submit", ring.submit());
        settle().await;
        t.note("completions in the queue", unreaped(&mut ring));
    }
    t.note("what completed", tags(reap(&mut ring, 4).await));
}

/// A submission queue that is held is a view of its own: it takes a sync
/// to hand its pushes to the kernel, and another to see what the kernel took.
async fn a_held_submission_queue_publishes_on_sync(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    // SAFETY: the one handle on the submission queue, while it is there.
    let mut submissions = unsafe { ring.submission_shared() };
    t.note("push", push(&mut submissions, 1));
    t.note("submit, before a sync", ring.submit());
    submissions.sync();
    t.note("submit, after it", ring.submit());
    t.note("entries queued, before another sync", submissions.len());
    submissions.sync();
    t.note("entries queued, after it", submissions.len());
    drop(submissions);
    t.note("what completed", tags(reap(&mut ring, 1).await));
}

/// `submit` hands the kernel all that is queued, and returns how many
/// entries that was.
async fn submit_returns_how_many_entries_it_took(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    t.note("with nothing queued", ring.submit());
    queue(&mut ring, [1, 2, 3]);
    t.note("with three queued", ring.submit());
    t.note("once more", ring.submit());
    queue(&mut ring, [4]);
    t.note("by a submitter, with one queued", ring.submitter().submit());
    t.note("what completed", tags(reap(&mut ring, 4).await));
}

/// A submit stops at an entry that the kernel cannot prepare. That entry
/// fails, and what is queued behind it stays queued for the next submit.
async fn a_submit_stops_at_an_entry_it_cannot_prepare(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    // No write takes a buffer of the kernel's choosing: to ask for one is
    // EOPNOTSUPP, as the kernel reads the entry.
    let write = opcode::Write::new(types::Fd(-1), ptr::null(), 0).build();
    let unprepared = write.flags(squeue::Flags::BUFFER_SELECT).user_data(2);
    queue(&mut ring, [1]);
    // SAFETY: the entry points at no memory.
    unsafe { ring.submission().push(&unprepared).unwrap() };
    queue(&mut ring, [3]);
    t.note("submit, with three queued", ring.submit());
    t.note("entries queued", ring.submission().len());
    settle().await;
    t.note("what completed", tags(drain(&mut ring)));
    t.note("submit again", ring.submit());
    settle().await;
    t.note("what completed then", tags(drain(&mut ring)));
}

/// What the kernel cannot start, it fails as it takes it: the completion
/// of such an entry is in the queue when `submit` returns.
async fn a_failed_entry_completes_as_it_is_submitted(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    queue(&mut ring, [1, 2]);
    t.note("submit", ring.submit());
    t.note("completions in the queue", unreaped(&mut ring));
    let completions = reap(&mut ring, 2).await;
    t.note("user_data, result, flags", carried(completions));
}

/// `submit_and_wait` returns how many entries it submitted, once the
/// completions it waits for are in the queue: at once, when they are.
async fn submit_and_wait_waits_for_completions(t: &mut Transcript) {
    let file = std_fs::File::create(t.path("file")).unwrap();
    let sync = opcode::Fsync::new(types::Fd(file.as_raw_fd())).build();
    let mut ring = IoUring::new(4).unwrap();
    for user_data in 1..=3 {
        let entry = sync.clone().user_data(user_data);
        // SAFETY: an fsync points at no memory.
        unsafe { ring.submission().push(&entry).unwrap() };
    }
    t.note("submit and wait for three", ring.submit_and_wait(3));
    t.note("completions in the queue", unreaped(&mut ring));
    t.note("wait for three again", ring.submit_and_wait(3));
    let completions = reap(&mut ring, 3).await;
    t.note("user_data, result, flags", carried(completions));
}

/// A wait with a timeout gives up when the time has passed: with nothing
/// under way to wait for, it fails with ETIME, which is errno 62.
async fn submit_with_args_gives_up_at_its_timeout(t: &mut Transcript) {
    let ring = IoUring::new(2).unwrap();
    // A millisecond: the wait ends the same however long it is.
    t.note("a wait for one completion", wait(&ring, 1, 1_000_000));
}

/// A submit that waits for nothing returns at once, whatever its timeout
/// says: the kernel does not look at one it has no use for.
async fn a_wait_for_nothing_takes_any_timeout(t: &mut Transcript) {
    let ring = IoUring::new(2).unwrap();
    t.note("a millisecond", wait(&ring, 0, 1_000_000));
    t.note("a second of nanoseconds", wait(&ring, 0, 1_000_000_000));
}

/// A handle on the completion queue starts with what the queue holds: it
/// needs no sync to see what completed before it was made.
async fn a_new_handle_sees_completions_without_a_sync(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    queue(&mut ring, [1, 2]);
    t.note("submit", ring.submit());
    settle().await;
    let mut completions = ring.completion();
    t.note("completions, empty", seen(&completions));
    t.note("taken", tags(completions.by_ref()));
    completions.sync();
    t.note("taken after a sync", tags(completions));
}

/// A handle on the completion queue sees the queue as it was when the
/// handle was made, or when it last synced: none of what completed since.
async fn a_held_handle_sees_new_completions_once_synced(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    queue(&mut ring, [1, 2]);
    // SAFETY: the one handle on the completion queue, while it is there.
    let mut completions = unsafe { ring.completion_shared() };
    t.note("completions, empty", seen(&completions));
    t.note("submit", ring.submit());
    settle().await;
    t.note("once two completed", seen(&completions));
    t.note("the next one", completions.next().map(tag));
    completions.sync();
    t.note("after a sync", seen(&completions));
    t.note("taken", tags(completions));
}

/// The completion queue is an iterator that knows how much it has left:
/// its size hint is the number of completions it holds.
async fn a_completion_queue_hints_at_its_length(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    queue(&mut ring, [1, 2]);
    t.note("submit", ring.submit());
    settle().await;
    let mut completions = ring.completion();
    completions.sync();
    t.note("completions", completions.len());
    t.note("size hint", completions.size_hint());
    t.note("taken", tags(completions.by_ref()));
    t.note("size hint then", completions.size_hint());
}

/// Completions that are not taken stay in the queue, for the handle that
/// left them there and for the next one.
async fn completions_are_taken_a_few_at_a_time(t: &mut Transcript) {
    let mut ring = IoUring::new(8).unwrap();
    queue(&mut ring, 1..=5);
    t.note("submit", ring.submit());
    settle().await;
    let mut completions = ring.completion();
    completions.sync();
    t.note("completions", completions.len());
    let mut taken: Vec<_> = completions.by_ref().take(2).collect();
    t.note("once two are taken", completions.len());
    completions.sync();
    t.note("after a sync", completions.len());
    taken.extend(completions.by_ref().take(1));
    drop(completions);
    let mut completions = ring.completion();
    completions.sync();
    t.note("left for another handle", completions.len());
    taken.extend(completions.by_ref());
    t.note("once those are taken, empty", seen(&completions));
    t.note("what completed", tags(taken));
}

/// Completions come out of the queue in the order they went in: what
/// completed before the next entry was submitted is taken before it.
async fn completions_are_taken_in_the_order_they_completed(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    for user_data in 1..=4 {
        queue(&mut ring, [user_data]);
        ring.submit().unwrap();
        settle().await;
    }
    let taken: Vec<_> = drain(&mut ring).into_iter().map(tag).collect();
    t.note("taken, in turn", taken);
}

/// The completion queue holds as many completions as it has entries. The
/// kernel keeps the rest, and hands it over at the next submit with room.
async fn a_full_completion_queue_holds_the_rest_back(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    let submits = [[1, 2], [3, 4], [5, 6]].map(|round| {
        queue(&mut ring, round);
        ring.submit()
    });
    t.note("submits", submits);
    settle().await;
    let first = drain(&mut ring);
    t.note("completions in the queue", first.len());
    t.note("a submit of nothing", ring.submit());
    let rest = drain(&mut ring);
    t.note("completions in the queue then", rest.len());
    t.note("what completed", tags(first.into_iter().chain(rest)));
}

/// A completion carries the `user_data` of its entry, whatever number and
/// whichever other entry has it too: zero, for an entry that was given none.
async fn user_data_comes_back_on_the_completion(t: &mut Transcript) {
    let mut ring = IoUring::new(8).unwrap();
    queue(&mut ring, [1, 7, 7, 1 << 63, u64::MAX]);
    // SAFETY: the entry points at no memory.
    unsafe { ring.submission().push(&failing()).unwrap() };
    t.note("submit", ring.submit());
    t.note("what completed", tags(reap(&mut ring, 6).await));
}

/// The flags of a completion are zero for a write, a read and an fsync of
/// a file, and for an entry that failed: none of them has more to say.
async fn a_plain_completion_carries_no_flags(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"hello").unwrap();
    let mut options = std_fs::OpenOptions::new();
    let file = options.read(true).write(true).open(&path).unwrap();
    let fd = types::Fd(file.as_raw_fd());
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 5];
    let write = opcode::Write::new(fd, b"world".as_ptr(), 5).offset(5);
    let read = opcode::Read::new(fd, buf.as_mut_ptr(), 5).offset(0);
    let sync = opcode::Fsync::new(fd);
    let entries = [write.build(), read.build(), sync.build(), failing()];
    for (user_data, entry) in (1..).zip(entries) {
        // SAFETY: `buf` stays in place until the read into it completed.
        unsafe { ring.submission().push(&entry.user_data(user_data)).unwrap() };
    }
    t.note("submit", ring.submit());
    let completions = reap(&mut ring, 4).await;
    t.note("user_data, result, flags", carried(completions));
    t.note("what was read", Bytes(buf));
}

/// Each ring has queues of its own: an entry is submitted by the ring it
/// was pushed on, and completes there.
async fn two_rings_keep_their_queues_apart(t: &mut Transcript) {
    let (mut one, mut other) = (IoUring::new(2).unwrap(), IoUring::new(8).unwrap());
    t.note("two descriptors", one.as_raw_fd() != other.as_raw_fd());
    queue(&mut one, [1, 2]);
    queue(&mut other, [3]);
    let queued = [one.submission().len(), other.submission().len()];
    t.note("entries queued", queued);
    t.note("the other submits", other.submit());
    settle().await;
    let queued = [one.submission().len(), other.submission().len()];
    t.note("entries queued then", queued);
    let completions = [unreaped(&mut one), unreaped(&mut other)];
    t.note("completions in the queues", completions);
    t.note("one submits", one.submit());
    settle().await;
    let completions = [unreaped(&mut one), unreaped(&mut other)];
    t.note("completions in the queues then", completions);
    t.note("what one completed", tags(reap(&mut one, 2).await));
    t.note("what the other completed", tags(reap(&mut other, 1).await));
}

/// Two rings work on one file at once: each completes its own write, and
/// a read through one finds what the other wrote.
async fn two_rings_share_a_file(t: &mut Transcript) {
    let mut options = std_fs::OpenOptions::new();
    options.read(true).write(true).create(true);
    let file = options.open(t.path("file")).unwrap();
    let fd = types::Fd(file.as_raw_fd());
    let (mut one, mut other) = (IoUring::new(2).unwrap(), IoUring::new(2).unwrap());
    let hello = opcode::Write::new(fd, b"hello".as_ptr(), 5).offset(0);
    let world = opcode::Write::new(fd, b"world".as_ptr(), 5).offset(5);
    let writes = [(&mut one, hello.build()), (&mut other, world.build())];
    for (user_data, (ring, write)) in (1..).zip(writes) {
        // SAFETY: what the entry writes is static.
        unsafe { ring.submission().push(&write.user_data(user_data)).unwrap() };
    }
    t.note("submits", [one.submit(), other.submit()]);
    let completions = reap(&mut one, 1).await;
    t.note("one's user_data, result, flags", carried(completions));
    t.note("the other's", carried(reap(&mut other, 1).await));
    let mut buf = [0; 10];
    let read = opcode::Read::new(fd, buf.as_mut_ptr(), 10).offset(0);
    let read = results(&mut one, &[read.build().user_data(1)]).await;
    t.note("a read through one", read);
    t.note("what was read", Bytes(buf));
}

cases!(
    a_ring_rounds_its_size_up_to_a_power_of_two,
    a_ring_of_no_entries_is_refused,
    a_ring_past_the_limit_is_refused,
    a_builder_sets_up_polling,
    a_submission_queue_counts_its_entries,
    a_full_submission_queue_refuses_a_push,
    an_entry_waits_to_be_submitted,
    completions_gather_while_more_is_submitted,
    a_held_submission_queue_publishes_on_sync,
    submit_returns_how_many_entries_it_took,
    a_submit_stops_at_an_entry_it_cannot_prepare,
    a_failed_entry_completes_as_it_is_submitted,
    submit_and_wait_waits_for_completions,
    submit_with_args_gives_up_at_its_timeout,
    a_wait_for_nothing_takes_any_timeout,
    a_new_handle_sees_completions_without_a_sync,
    a_held_handle_sees_new_completions_once_synced,
    a_completion_queue_hints_at_its_length,
    completions_are_taken_a_few_at_a_time,
    completions_are_taken_in_the_order_they_completed,
    a_full_completion_queue_holds_the_rest_back,
    user_data_comes_back_on_the_completion,
    a_plain_completion_carries_no_flags,
    two_rings_keep_their_queues_apart,
    two_rings_share_a_file,
);
