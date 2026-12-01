use super::io_uring::squeue::Flags;
use super::io_uring::types::{Fd, FsyncFlags, SubmitArgs, Timespec};
use super::io_uring::{cqueue, opcode, squeue, IoUring};
use super::*;
use std::borrow::Borrow;
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::ptr;

/// A millisecond, for a wait to give up after: the wait ends the same
/// however long it is.
const BRIEF: Timespec = Timespec::new().nsec(1_000_000);

/// A nop that carries `user_data`.
fn nop(user_data: u64) -> squeue::Entry {
    opcode::Nop::new().build().user_data(user_data)
}

/// An entry that the kernel fails as it takes it, with EBADF: a read of
/// nothing, from a descriptor that is not open.
fn doomed() -> squeue::Entry {
    opcode::Read::new(Fd(-1), ptr::null_mut(), 0).build()
}

/// Queues `entries` on `ring`.
fn queue(ring: &mut IoUring, entries: impl IntoIterator<Item = squeue::Entry>) {
    let mut submissions = ring.submission();
    for entry in entries {
        // SAFETY: no entry of these cases points at memory.
        unsafe { submissions.push(&entry).unwrap() };
    }
}

/// Queues a nop on `ring` for each of `user_data`.
fn nops(ring: &mut IoUring, user_data: impl IntoIterator<Item = u64>) {
    queue(ring, user_data.into_iter().map(nop))
}

/// Submits a nop on `ring` for each of `user_data`, and lets them
/// complete.
async fn complete(ring: &mut IoUring, user_data: impl IntoIterator<Item = u64>) {
    nops(ring, user_data);
    ring.submit().unwrap();
    settle().await
}

/// Pushes a nop for each of `user_data` on `ring`, all at once, and says
/// how the push went.
fn push_nops(ring: &mut IoUring, user_data: &[u64]) -> Result<(), String> {
    let entries: Vec<_> = user_data.iter().copied().map(nop).collect();
    // SAFETY: a nop points at no memory.
    let push = unsafe { ring.submission().push_multiple(&entries) };
    push.map_err(|full| full.to_string())
}

/// The `user_data` of `completions`, in the order given.
fn tags<C: Borrow<cqueue::Entry>>(completions: impl IntoIterator<Item = C>) -> Vec<u64> {
    let completions = completions.into_iter();
    let tags = completions.map(|completion| completion.borrow().user_data());
    tags.collect()
}

/// `tags`, in order: for completions whose order is not the point.
fn sorted(mut tags: Vec<u64>) -> Vec<u64> {
    tags.sort();
    tags
}

/// The `user_data` and the result of each of `completions`, in the order
/// given.
fn outcomes(completions: &[cqueue::Entry]) -> Vec<(u64, Ret)> {
    let outcome = |completion: &cqueue::Entry| {
        let result = Ret(completion.result());
        (completion.user_data(), result)
    };
    completions.iter().map(outcome).collect()
}

/// How many completions are in the queue of `ring`.
fn unreaped(ring: &mut IoUring) -> usize {
    let mut completions = ring.completion();
    completions.sync();
    completions.len()
}

/// Takes the completions that are in the queue of `ring`: the `user_data`
/// of each, in the order the queue has them.
fn drain(ring: &mut IoUring) -> Vec<u64> {
    let mut completions = ring.completion();
    completions.sync();
    tags(completions)
}

/// How many completions are in the queue of `ring`, and whether that is
/// all it has room for.
fn counts(ring: &mut IoUring) -> (usize, bool) {
    let mut completions = ring.completion();
    completions.sync();
    (completions.len(), completions.is_full())
}

/// How many completions are in the queue of `ring`, how many the kernel
/// dropped for want of room, and whether it holds some back instead.
fn held_back(ring: &mut IoUring) -> (usize, u32, bool) {
    let holds = ring.submission().cq_overflow();
    let mut completions = ring.completion();
    completions.sync();
    (completions.len(), completions.overflow(), holds)
}

/// Fills a slice that has room for `room` completions from `completions`.
/// Returns the `user_data` of what that took, in order.
fn fill(completions: &mut cqueue::CompletionQueue<'_>, room: usize) -> Vec<u64> {
    let mut slots: Vec<_> = (0..room).map(|_| MaybeUninit::uninit()).collect();
    tags(completions.fill(&mut slots).iter())
}

/// How many submission entries and how many completion entries `ring`
/// says it has.
fn sizes(ring: &IoUring) -> (u32, u32) {
    let params = ring.params();
    (params.sq_entries(), params.cq_entries())
}

/// A ring of `entries` submission entries, built to have `completions`
/// completion entries.
fn sized(entries: u32, completions: u32) -> io::Result<IoUring> {
    IoUring::builder().setup_cqsize(completions).build(entries)
}

/// A file that holds the ten digits.
fn digits(t: &Transcript) -> PathBuf {
    let path = t.path("file");
    std_fs::write(&path, b"0123456789").unwrap();
    path
}

/// The descriptor of `file`, for an entry to name.
fn fd(file: &std_fs::File) -> Fd {
    Fd(file.as_raw_fd())
}

/// An fsync of `fd` that carries `flags`.
fn fsync(fd: Fd, flags: FsyncFlags) -> squeue::Entry {
    opcode::Fsync::new(fd).flags(flags).build()
}

/// Submits `entries` together and waits for them all. Returns what each
/// came to, in the order of `entries`.
async fn batch(ring: &mut IoUring, entries: impl IntoIterator<Item = squeue::Entry>) -> Vec<Ret> {
    let numbered = entries.into_iter().zip(1..);
    let numbered: Vec<_> = numbered.map(|(entry, n)| entry.user_data(n)).collect();
    results(ring, &numbered).await
}

/// Submits `entry` and waits for it. Returns what it came to.
async fn one(ring: &mut IoUring, entry: squeue::Entry) -> Ret {
    batch(ring, [entry]).await.remove(0)
}

/// A nop does nothing, and completes with zero. Its completion carries
/// the `user_data` of its entry, and no flags.
async fn a_nop_completes_with_zero(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    nops(&mut ring, [7]);
    t.note("submit", ring.submit());
    let completions = reap(&mut ring, 1).await;
    t.note("user_data and result", outcomes(&completions));
    t.note("flags", completions[0].flags());
}

/// A nop has nothing to wait for: it has completed by the time `submit`
/// returns.
async fn a_nop_has_completed_when_submit_returns(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    nops(&mut ring, [1, 2, 3]);
    t.note("completions, with three nops queued", unreaped(&mut ring));
    t.note("submit", ring.submit());
    t.note("completions then", unreaped(&mut ring));
    t.note("what completed", sorted(drain(&mut ring)));
}

/// The ring completes nops as it takes them, so their completions are in
/// the order that their entries were queued in.
async fn nops_complete_in_the_order_they_were_queued(t: &mut Transcript) {
    let mut ring = IoUring::new(8).unwrap();
    nops(&mut ring, [5, 3, 8, 1, 7, 2, 6, 4]);
    t.note("submit", ring.submit());
    let completions = reap(&mut ring, 8).await;
    t.note("completed in the order", tags(&completions));
}

/// An fsync flagged DATASYNC is an `fdatasync`: it completes with zero
/// through any descriptor that is open, of a file or of a directory.
async fn a_datasync_completes_with_zero(t: &mut Transcript) {
    let path = digits(t);
    let reader = std_fs::File::open(&path).unwrap();
    let mut options = std_fs::OpenOptions::new();
    let writer = options.write(true).open(&path).unwrap();
    let dir = std_fs::File::open(t.root()).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let syncs = [&reader, &writer, &dir].map(|file| fsync(fd(file), FsyncFlags::DATASYNC));
    let syncs = batch(&mut ring, syncs).await;
    t.note("open to read, open to write, and a directory", syncs);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// An fsync may name a range of bytes to sync. It completes with zero
/// wherever the range lies: in the file, across its end, or past it.
async fn an_fsync_of_a_range_completes_with_zero(t: &mut Transcript) {
    let path = digits(t);
    let file = std_fs::File::open(&path).unwrap();
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let range = |offset, len| opcode::Fsync::new(fd).offset(offset).len(len);
    let ranges = [range(1, 2), range(8, 4), range(100, 10)];
    let ranges = batch(&mut ring, ranges.map(opcode::Fsync::build)).await;
    t.note("in the file, across its end, and past it", ranges);
    let data = range(1, 2).flags(FsyncFlags::DATASYNC).build();
    t.note("flagged DATASYNC", one(&mut ring, data).await);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// DATASYNC is the one flag of an fsync. The kernel refuses an entry that
/// carries another as invalid, before it looks at the descriptor. It does
/// from Linux 5.18 on: 5.17 looked the descriptor up first, and said EBADF.
async fn an_fsync_with_an_unknown_flag_is_invalid(t: &mut Transcript) {
    let file = std_fs::File::open(digits(t)).unwrap();
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let unknown = FsyncFlags::from_bits_retain(1 << 31);
    t.note("of a file", one(&mut ring, fsync(fd, unknown)).await);
    let both = fsync(fd, unknown | FsyncFlags::DATASYNC);
    t.note("with DATASYNC beside it", one(&mut ring, both).await);
    let unopened = Fd(-1);
    let flagged = one(&mut ring, fsync(unopened, unknown)).await;
    t.note("of a descriptor that is not open", flagged);
    let known = one(&mut ring, fsync(unopened, FsyncFlags::DATASYNC)).await;
    t.note("of that, with DATASYNC alone", known);
}

/// `push_multiple` queues entries as so many pushes would: in order,
/// behind what is queued.
async fn push_multiple_queues_its_entries_in_order(t: &mut Transcript) {
    let mut ring = IoUring::new(8).unwrap();
    nops(&mut ring, [1]);
    t.note("push three, behind one", push_nops(&mut ring, &[4, 2, 3]));
    t.note("entries queued", ring.submission().len());
    t.note("submit", ring.submit());
    let completions = reap(&mut ring, 4).await;
    t.note("completed in the order", tags(&completions));
}

/// `push_multiple` queues all of its entries or none of them: with room
/// for fewer it fails, and leaves the queue as it was.
async fn push_multiple_queues_all_or_nothing(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    nops(&mut ring, [1]);
    let four = push_nops(&mut ring, &[2, 3, 4, 5]);
    t.note("push four, with room for three", four);
    t.note("entries queued", ring.submission().len());
    t.note("push three", push_nops(&mut ring, &[2, 3, 4]));
    t.note("entries queued then", ring.submission().len());
    let another = push_nops(&mut ring, &[5]);
    t.note("push one, with room for none", another);
    t.note("push none", push_nops(&mut ring, &[]));
    t.note("submit", ring.submit());
    let completions = reap(&mut ring, 4).await;
    t.note("what completed", sorted(tags(&completions)));
}

/// The completion queue tells how many completions it has room for: twice
/// the submission entries of the ring, or what the ring was built to have.
async fn a_completion_queue_tells_its_capacity(t: &mut Transcript) {
    for asked in [1, 2, 3, 100] {
        let mut ring = IoUring::new(asked).unwrap();
        let capacity = ring.completion().capacity();
        t.note(&format!("of a ring asked for {asked}"), capacity);
    }
    let mut ring = sized(4, 64).unwrap();
    let capacity = ring.completion().capacity();
    t.note("of a ring built for 64 completions", capacity);
}

/// The completion queue is full when it holds as many completions as it
/// has room for, and has room again once one is taken.
async fn a_completion_queue_is_full_at_its_capacity(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    t.note("capacity", ring.completion().capacity());
    t.note("completions, full", counts(&mut ring));
    complete(&mut ring, [1, 2]).await;
    t.note("after two nops", counts(&mut ring));
    complete(&mut ring, [3, 4]).await;
    t.note("after two more", counts(&mut ring));
    let mut completions = ring.completion();
    completions.sync();
    let first = completions.next();
    let left = (completions.len(), completions.is_full());
    t.note("once one is taken", left);
    let all = first.into_iter().chain(completions);
    t.note("what completed", sorted(tags(all)));
}

/// The kernel drops no completion, so `overflow` stays at zero. What
/// completes with the queue full it holds back, as `cq_overflow` tells,
/// and hands over when it is entered with room in the queue.
async fn a_full_completion_queue_drops_nothing(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    for round in [[1, 2], [3, 4], [5, 6]] {
        nops(&mut ring, round);
        t.note("submit two nops", ring.submit());
        settle().await;
        t.note("completions, dropped, held back", held_back(&mut ring));
    }
    t.note("taken", sorted(drain(&mut ring)));
    t.note("then", held_back(&mut ring));
    t.note("a submit of nothing", ring.submit());
    t.note("after it", held_back(&mut ring));
    t.note("taken then", sorted(drain(&mut ring)));
}

/// What completes while the kernel holds completions back goes behind
/// them, even with room in the queue again: the order of completion holds.
/// It does from Linux 6.1 on: 6.0 put what completed into the queue,
/// ahead of what it held back.
async fn completions_keep_their_order_past_a_full_queue(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    for round in [[1, 2], [3, 4], [5, 6]] {
        complete(&mut ring, round).await;
    }
    t.note("taken from the full queue", drain(&mut ring));
    nops(&mut ring, [7, 8]);
    t.note("submit two more nops", ring.submit());
    settle().await;
    t.note("taken then", drain(&mut ring));
}

/// `fill` takes completions into a slice, in order: as many as the slice
/// has room for, or as many as there are.
async fn fill_takes_completions_into_a_slice(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    complete(&mut ring, [1, 2, 3]).await;
    let mut completions = ring.completion();
    completions.sync();
    t.note("into room for two", fill(&mut completions, 2));
    t.note("left in the queue", completions.len());
    t.note("into no room", fill(&mut completions, 0));
    t.note("into room for four", fill(&mut completions, 4));
    t.note("with none left", fill(&mut completions, 4));
}

/// The entries of a chain run one after the other, so their completions
/// are in the order of the chain.
async fn a_chain_of_nops_completes_in_order(t: &mut Transcript) {
    let mut ring = IoUring::new(8).unwrap();
    let links = [3, 1, 4].map(|user_data| nop(user_data).flags(Flags::IO_LINK));
    queue(&mut ring, links.into_iter().chain([nop(2)]));
    t.note("submit", ring.submit());
    let completions = reap(&mut ring, 4).await;
    t.note("user_data and result, as completed", outcomes(&completions));
}

/// An entry that fails cuts its chain: the nops linked behind it are
/// cancelled, to the end of the chain. The entry after that runs.
async fn a_failure_cancels_the_nops_linked_behind_it(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let failure = doomed().flags(Flags::IO_LINK).user_data(1);
    let entries = [failure, nop(2).flags(Flags::IO_LINK), nop(3), nop(4)];
    let results = results(&mut ring, &entries).await;
    t.note("a failure, two nops linked behind it, and a nop", results);
}

/// SKIP_SUCCESS has the ring post no completion for an entry that
/// succeeds. One that fails is posted as ever.
async fn a_success_flagged_to_skip_posts_no_completion(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let skipped = nop(1).flags(Flags::SKIP_SUCCESS);
    let failed = doomed().flags(Flags::SKIP_SUCCESS).user_data(3);
    queue(&mut ring, [skipped, nop(2), failed]);
    let three = ring.submit();
    t.note("submit a nop to skip, a nop, and a failure to skip", three);
    let mut completions = reap(&mut ring, 2).await;
    completions.sort_by_key(cqueue::Entry::user_data);
    t.note("user_data and result", outcomes(&completions));
    let another = soon(reap(&mut ring, 1)).await;
    t.note("another completion", another.map(tags));
}

/// `setup_cqsize` asks for a completion queue of a size of its own, which
/// the kernel rounds up to a power of two. The size of the submission
/// queue will do.
async fn a_builder_sets_the_size_of_the_completion_queue(t: &mut Transcript) {
    for (entries, completions) in [(4, 64), (4, 33), (4, 5), (4, 4), (3, 100)] {
        let ring = sized(entries, completions);
        let asked = format!("{entries} entries, {completions} completions");
        t.note(&asked, ring.as_ref().map(sizes));
    }
}

/// A completion queue smaller than the submission queue, once both are
/// rounded up, is EINVAL. So is one of no entries, or of more than 65536.
async fn a_completion_queue_of_a_bad_size_is_refused(t: &mut Transcript) {
    for (entries, completions) in [(4, 0), (4, 2), (8, 4), (8, 5), (4, 65536), (4, 65537)] {
        let ring = sized(entries, completions);
        let asked = format!("{entries} entries, {completions} completions");
        t.note(&asked, ring.as_ref().map(sizes));
    }
}

/// A completion queue of a size of its own holds that many completions
/// before the kernel holds any back.
async fn a_larger_completion_queue_holds_more(t: &mut Transcript) {
    let mut ring = sized(2, 8).unwrap();
    for round in [[1, 2], [3, 4], [5, 6], [7, 8]] {
        complete(&mut ring, round).await;
    }
    t.note("completions, after eight nops", unreaped(&mut ring));
    t.note("held back", ring.submission().cq_overflow());
    complete(&mut ring, [9, 10]).await;
    t.note("completions, after two more", unreaped(&mut ring));
    t.note("held back then", ring.submission().cq_overflow());
    t.note("taken", sorted(drain(&mut ring)));
    t.note("a submit of nothing", ring.submit());
    t.note("taken then", sorted(drain(&mut ring)));
}

/// A wait with a time out is over once as many completions are there as
/// it waits for, and returns how many entries it submitted.
async fn a_wait_with_a_time_out_ends_once_enough_completed(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    nops(&mut ring, [1, 2]);
    // An hour: what ends this wait is that the nops have completed.
    let hour = Timespec::new().sec(3600);
    let args = SubmitArgs::new().timespec(&hour);
    let waited = ring.submitter().submit_with_args(2, &args);
    t.note("a wait for two, with two nops queued", waited);
    t.note("what completed", sorted(drain(&mut ring)));
}

/// With nothing to wait for, a wait gives up when its time is up: that is
/// ETIME, which is error 62. A time out of no time is up at once.
async fn a_wait_gives_up_when_its_time_is_up(t: &mut Transcript) {
    let ring = IoUring::new(2).unwrap();
    let args = SubmitArgs::new().timespec(&BRIEF);
    let waited = ring.submitter().submit_with_args(1, &args);
    t.note("a wait for one completion", waited);
    let no_time = Timespec::new();
    let args = SubmitArgs::new().timespec(&no_time);
    let waited = ring.submitter().submit_with_args(1, &args);
    t.note("with a time out of no time", waited);
}

/// A wait that gives up tells of no error once it has submitted entries:
/// it returns how many, though nothing completed for it.
async fn a_wait_that_submitted_entries_gives_up_without_an_error(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    // Skipped, the nop posts no completion for the wait to find.
    queue(&mut ring, [nop(1).flags(Flags::SKIP_SUCCESS)]);
    let args = SubmitArgs::new().timespec(&BRIEF);
    let waited = ring.submitter().submit_with_args(1, &args);
    t.note("a wait for one, with a nop queued that posts none", waited);
    t.note("completions in the queue", unreaped(&mut ring));
}

/// A wait that gives up with completions in the queue tells of no error,
/// though they are fewer than it waited for. With none there, it does.
async fn a_wait_gives_up_without_an_error_while_completions_are_there(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    complete(&mut ring, [1]).await;
    let args = SubmitArgs::new().timespec(&BRIEF);
    let waited = ring.submitter().submit_with_args(2, &args);
    t.note("a wait for two, with one completion there", waited);
    t.note("taken", drain(&mut ring));
    let waited = ring.submitter().submit_with_args(2, &args);
    t.note("the same wait, with none there", waited);
}

/// The kernel takes a time out as it is given: a billion nanoseconds,
/// more than a timespec should hold, are no error to it. With nothing
/// there, the wait gives up as after any time out. With what it waits for
/// there, or with none to wait for, it returns at once as ever.
async fn a_time_out_of_a_billion_nanoseconds_is_valid(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let second = Timespec::new().nsec(1_000_000_000);
    let args = SubmitArgs::new().timespec(&second);
    // This wait goes by its time out, so it takes the second: a billion
    // is the fewest nanoseconds that a timespec should not hold.
    let waited = ring.submitter().submit_with_args(1, &args);
    t.note("a wait for one, with none there", waited);
    complete(&mut ring, [1]).await;
    // The nop has completed, so this wait is over before the second starts.
    let waited = ring.submitter().submit_with_args(1, &args);
    t.note("a wait for one, with one completion there", waited);
    let waited = ring.submitter().submit_with_args(0, &args);
    t.note("a wait for none", waited);
    t.note("taken", drain(&mut ring));
}

/// A ring splits into its submitter and its two queues. Each queue is
/// then a view of its own: the kernel sees a push once the submission
/// queue syncs, and the completion queue a completion once it syncs.
async fn a_split_ring_works_through_its_parts(t: &mut Transcript) {
    let mut ring = IoUring::new(2).unwrap();
    let (submitter, mut submissions, mut completions) = ring.split();
    // SAFETY: a nop points at no memory.
    let push = unsafe { submissions.push(&nop(1)) };
    t.note("push a nop", push.map_err(|full| full.to_string()));
    t.note("submit, before the submissions sync", submitter.submit());
    submissions.sync();
    t.note("submit, after it", submitter.submit());
    settle().await;
    t.note("completions, before they sync", completions.len());
    completions.sync();
    t.note("completions, after it", completions.len());
    t.note("taken", tags(completions));
}

cases!(
    a_nop_completes_with_zero,
    a_nop_has_completed_when_submit_returns,
    nops_complete_in_the_order_they_were_queued,
    a_datasync_completes_with_zero,
    an_fsync_of_a_range_completes_with_zero,
    an_fsync_with_an_unknown_flag_is_invalid,
    push_multiple_queues_its_entries_in_order,
    push_multiple_queues_all_or_nothing,
    a_completion_queue_tells_its_capacity,
    a_completion_queue_is_full_at_its_capacity,
    a_full_completion_queue_drops_nothing,
    completions_keep_their_order_past_a_full_queue,
    fill_takes_completions_into_a_slice,
    a_chain_of_nops_completes_in_order,
    a_failure_cancels_the_nops_linked_behind_it,
    a_success_flagged_to_skip_posts_no_completion,
    a_builder_sets_the_size_of_the_completion_queue,
    a_completion_queue_of_a_bad_size_is_refused,
    a_larger_completion_queue_holds_more,
    a_wait_with_a_time_out_ends_once_enough_completed,
    a_wait_gives_up_when_its_time_is_up,
    a_wait_that_submitted_entries_gives_up_without_an_error,
    a_wait_gives_up_without_an_error_while_completions_are_there,
    a_time_out_of_a_billion_nanoseconds_is_valid,
    a_split_ring_works_through_its_parts,
);
