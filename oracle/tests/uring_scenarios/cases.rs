use super::io_uring::{cqueue, opcode, squeue, types, IoUring};
use super::*;
use std::cell::RefCell;
use std::io::{self, Write};
use std::os::fd::AsRawFd;
use std::path::Path;
use tokio::io::Interest;
use tokio::sync::oneshot;
use tokio::task::spawn_blocking;
use tokio::{join, select};

/// The length of a block: not that of a page, so that blocks share pages.
const BLOCK: usize = 1000;

/// The records of a log.
const RECORDS: [&[u8]; 3] = [b"put a 1\n", b"put b 2\n", b"del a\n"];

/// Bytes that tell where in a file they belong: the pattern is as long as
/// a prime, so no two blocks are alike.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// Where block `n` starts.
fn at(n: usize) -> u64 {
    (n * BLOCK) as u64
}

/// Opens the file at `path` to read and to write, and makes it if it is
/// not there.
fn open(path: &Path) -> std_fs::File {
    let mut options = std_fs::OpenOptions::new();
    options.read(true).write(true).create(true);
    options.open(path).unwrap()
}

fn fd(file: &std_fs::File) -> types::Fd {
    types::Fd(file.as_raw_fd())
}

/// A read that fills `buf` from `offset` on. The caller keeps `buf` alive,
/// and in place, until the read has completed.
fn read(fd: types::Fd, buf: &mut [u8], offset: u64) -> squeue::Entry {
    let read = opcode::Read::new(fd, buf.as_mut_ptr(), buf.len() as u32);
    read.offset(offset).build()
}

/// A write of `bytes` at `offset`. The caller keeps `bytes` alive, and in
/// place, until the write has completed.
fn write(fd: types::Fd, bytes: &[u8], offset: u64) -> squeue::Entry {
    let write = opcode::Write::new(fd, bytes.as_ptr(), bytes.len() as u32);
    write.offset(offset).build()
}

fn fsync(fd: types::Fd) -> squeue::Entry {
    opcode::Fsync::new(fd).build()
}

/// A write of each block of `data` to where the block belongs in the
/// file, with the number of the block for its user_data.
fn blocks(fd: types::Fd, data: &[u8]) -> impl DoubleEndedIterator<Item = squeue::Entry> + '_ {
    let blocks = data.chunks(BLOCK).enumerate();
    blocks.map(move |(n, block)| write(fd, block, at(n)).user_data(n as u64))
}

/// A write of each record of the log, to where the record before it ends.
fn records(fd: types::Fd) -> Vec<squeue::Entry> {
    let mut end = 0;
    let place = |record: &&[u8]| {
        let start = end;
        end += record.len() as u64;
        write(fd, record, start)
    };
    RECORDS.iter().map(place).collect()
}

/// Puts `entry` in the submission queue of `ring`. The caller keeps the
/// buffer of the entry alive, and in place, until the entry has completed.
fn push(ring: &mut IoUring, entry: &squeue::Entry) {
    // SAFETY: the buffer is the caller's to keep.
    unsafe { ring.submission().push(entry).unwrap() }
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

/// Puts `ring` behind an `AsyncFd`, for a task to wait on.
fn waited_on<T: AsRawFd>(ring: T) -> AsyncFd<T> {
    // Tokio has a newer name for this, and the simulation only this one.
    #[allow(deprecated)]
    let ready = AsyncFd::with_interest(ring, Interest::READABLE);
    ready.unwrap()
}

/// Waits until the ring has a completion to reap, and leaves it there.
async fn completed(ring: &IoUring) {
    let ready = waited_on(ring.as_raw_fd());
    ready.readable().await.unwrap().clear_ready();
}

/// What `completions` came to, in the order of their user_data: a ring
/// completes in an order of its own.
fn in_order(mut completions: Vec<cqueue::Entry>) -> Vec<Ret> {
    completions.sort_by_key(cqueue::Entry::user_data);
    let results = completions.iter().map(|done| Ret(done.result()));
    results.collect()
}

/// A round of a ring: submits what is queued and reaps it into `done`.
/// Returns what the submit came to.
async fn round(ring: &mut IoUring, done: &mut Vec<cqueue::Entry>) -> usize {
    let submitted = ring.submit().unwrap();
    done.extend(reap(ring, submitted).await);
    submitted
}

/// Blocks written in one batch, each at an offset of its own, are all in
/// the file once the batch is reaped, and a batch of reads gets them back.
async fn a_batch_of_writes_is_read_back_by_a_batch_of_reads(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(8).unwrap();
    let data = pattern(8 * BLOCK);
    let written = batch(&mut ring, blocks(fd, &data).rev()).await;
    t.note("eight writes, the last block first", written);
    let mut back = vec![0; data.len()];
    let slots = back.chunks_mut(BLOCK).enumerate();
    let reads = slots.map(|(n, slot)| read(fd, slot, at(n)));
    t.note("eight reads", batch(&mut ring, reads).await);
    t.note("the reads got what was written", back == data);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// Writes that submit_and_wait waited for are done, reaped or not: reads
/// submitted after them find what they wrote, with every completion left
/// in the ring until the end.
async fn a_batch_of_reads_finds_writes_that_were_not_reaped(t: &mut Transcript) {
    let path = t.path("file");
    let data = pattern(8 * BLOCK);
    // As long as it will be: a read is of a whole block, whatever it finds.
    std_fs::write(&path, vec![b'.'; data.len()]).unwrap();
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(16).unwrap();
    for entry in blocks(fd, &data) {
        push(&mut ring, &entry);
    }
    t.note("submit_and_wait for the writes", ring.submit_and_wait(8));
    let mut back = vec![0; data.len()];
    for (n, slot) in back.chunks_mut(BLOCK).enumerate() {
        push(&mut ring, &read(fd, slot, at(n)).user_data(8 + n as u64));
    }
    let waited = ring.submit_and_wait(16);
    t.note("submit_and_wait for the reads as well", waited);
    let done = reap(&mut ring, 16).await;
    t.note("the writes, then the reads", in_order(done));
    t.note("the reads got what was written", back == data);
    let written = std_fs::read(&path);
    t.note("the file is the data", written.map(|file| file == data));
}

/// A file is made as long as it will be and filled in piece by piece, in
/// no order: the pieces that are yet to come read as zeros.
async fn a_file_is_filled_in_piece_by_piece(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let fd = fd(&file);
    t.note("make the file sixteen bytes long", file.set_len(16));
    let mut ring = IoUring::new(4).unwrap();
    let pieces = [write(fd, b"cccc", 8), write(fd, b"aaaa", 0)];
    let written = batch(&mut ring, pieces).await;
    t.note("the third piece and the first", written);
    let mut whole = [b'.'; 20];
    let found = one(&mut ring, read(fd, &mut whole, 0)).await;
    t.note("read the file", found);
    t.note("what it holds", Bytes(whole));
    let pieces = [write(fd, b"dddd", 12), write(fd, b"bbbb", 4)];
    let written = batch(&mut ring, pieces).await;
    t.note("the fourth piece and the second", written);
    let found = one(&mut ring, read(fd, &mut whole, 0)).await;
    t.note("read it again", found);
    t.note("what it holds then", Bytes(whole));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A log takes a record with a write, makes it last with an fsync, and
/// acknowledges it only then: one step is reaped before the next goes in.
async fn a_log_acknowledges_a_record_once_it_is_synced(t: &mut Transcript) {
    let path = t.path("log");
    let log = open(&path);
    let fd = fd(&log);
    let mut ring = IoUring::new(4).unwrap();
    let mut end = 0;
    for (record, n) in RECORDS.iter().zip(1..) {
        let written = one(&mut ring, write(fd, record, end)).await;
        let synced = one(&mut ring, fsync(fd)).await;
        end += record.len() as u64;
        let label = format!("record {n}, written and synced");
        t.note(&label, (written, synced));
        t.note("the log then", std_fs::read(&path).map(Bytes));
    }
}

/// A log hands all its records over at once and still syncs each after it
/// is written: an fsync linked behind a write starts once the write is
/// done.
async fn a_log_links_each_write_to_its_fsync(t: &mut Transcript) {
    let path = t.path("log");
    let log = open(&path);
    let fd = fd(&log);
    let mut ring = IoUring::new(8).unwrap();
    let linked = |write: squeue::Entry| [write.flags(squeue::Flags::IO_LINK), fsync(fd)];
    let steps = records(fd).into_iter().flat_map(linked);
    let results = batch(&mut ring, steps).await;
    t.note("each write, and the fsync behind it", results);
    t.note("the log", std_fs::read(&path).map(Bytes));
}

/// A group of records, written in one batch and synced with one fsync, is
/// there for whoever opens the log next: a new ring, on a new descriptor,
/// reads it back until a read comes to nothing.
async fn a_log_is_read_back_by_a_new_ring(t: &mut Transcript) {
    let path = t.path("log");
    {
        let log = open(&path);
        let fd = fd(&log);
        let mut ring = IoUring::new(4).unwrap();
        let written = batch(&mut ring, records(fd)).await;
        t.note("the writes of a group of records", written);
        t.note("one fsync for them all", one(&mut ring, fsync(fd)).await);
    }
    let log = std_fs::File::open(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let (mut found, mut reads) = (Vec::new(), Vec::new());
    let mut chunk = [0; 8];
    loop {
        let read = read(fd(&log), &mut chunk, found.len() as u64);
        let Ret(count) = one(&mut ring, read).await;
        reads.push(Ret(count));
        if count <= 0 {
            break;
        }
        found.extend(&chunk[..count as usize]);
    }
    t.note("the reads of the new ring", reads);
    t.note("the log they found", Bytes(found));
}

/// A store syncs its log before it changes its table. Once the table is
/// synced too, it cuts the log back to nothing and logs on from the top.
async fn a_checkpoint_cuts_the_log_back(t: &mut Transcript) {
    let paths = (t.path("log"), t.path("table"));
    let files = (open(&paths.0), open(&paths.1));
    let (log, table) = (fd(&files.0), fd(&files.1));
    let mut ring = IoUring::new(4).unwrap();
    t.note("log the changes", batch(&mut ring, records(log)).await);
    t.note("sync the log", one(&mut ring, fsync(log)).await);
    let change = write(table, b"b 2\n", 0);
    t.note("make them in the table", one(&mut ring, change).await);
    t.note("sync the table", one(&mut ring, fsync(table)).await);
    t.note("cut the log back", files.0.set_len(0));
    let mut buf = [b'.'; 8];
    t.note("read the log", one(&mut ring, read(log, &mut buf, 0)).await);
    t.note("what the read found", Bytes(buf));
    let next = write(log, b"put c 3\n", 0);
    t.note("log the next change", one(&mut ring, next).await);
    t.note("the log", std_fs::read(&paths.0).map(Bytes));
    t.note("the table", std_fs::read(&paths.1).map(Bytes));
}

/// A push into a full ring fails, so more work than a ring holds goes
/// through it in rounds: submit what is queued, reap it, and push again.
async fn work_goes_through_a_small_ring_in_rounds(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    let data = pattern(10 * BLOCK);
    let (mut rounds, mut done) = (Vec::new(), Vec::new());
    for entry in blocks(fd(&file), &data) {
        // SAFETY: `data` stays where it is until every write is reaped.
        while unsafe { ring.submission().push(&entry) }.is_err() {
            rounds.push(round(&mut ring, &mut done).await);
        }
    }
    rounds.push(round(&mut ring, &mut done).await);
    t.note("what each round submitted", rounds);
    t.note("the writes", in_order(done));
    let written = std_fs::read(&path);
    t.note("the file is the data", written.map(|file| file == data));
}

/// A ring is kept busy with a window of transfers in flight: every
/// completion that is reaped makes room for the next, until the work
/// runs out.
async fn a_window_of_transfers_is_kept_in_flight(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    let data = pattern(12 * BLOCK);
    let mut work = blocks(fd(&file), &data);
    for entry in work.by_ref().take(4) {
        push(&mut ring, &entry);
    }
    t.note("submit a window of four", ring.submit());
    let (mut done, mut after) = (Vec::new(), 0);
    while done.len() < 12 {
        done.extend(reap(&mut ring, 1).await);
        if let Some(entry) = work.next() {
            push(&mut ring, &entry);
            after += ring.submit().unwrap();
        }
    }
    t.note("submitted after that, one for each reaped", after);
    t.note("the writes", in_order(done));
    let written = std_fs::read(&path);
    t.note("the file is the data", written.map(|file| file == data));
}

/// One ring serves any number of files. Transfers to two of them, in
/// turns in one batch, each go to their own file.
async fn two_files_on_one_ring(t: &mut Transcript) {
    let (left, right) = (t.path("left"), t.path("right"));
    let files = (open(&left), open(&right));
    let (l, r) = (fd(&files.0), fd(&files.1));
    let mut ring = IoUring::new(8).unwrap();
    let writes = [
        write(l, b"left one, ", 0),
        write(r, b"right one, ", 0),
        write(l, b"left two", 10),
        write(r, b"right two", 11),
    ];
    let written = batch(&mut ring, writes).await;
    t.note("writes to the one and the other in turns", written);
    let (mut of_left, mut of_right) = ([b'.'; 24], [b'.'; 24]);
    let reads = [read(r, &mut of_right, 0), read(l, &mut of_left, 0)];
    let found = batch(&mut ring, reads).await;
    t.note("a read of the right one and of the left", found);
    t.note("what they read", (Bytes(of_right), Bytes(of_left)));
    t.note("the left file", std_fs::read(&left).map(Bytes));
    t.note("the right file", std_fs::read(&right).map(Bytes));
}

/// A file is copied through a ring a chunk at a time: a read of the one,
/// a write of what it read to the other, until a read comes to nothing.
async fn a_file_is_copied_a_chunk_at_a_time(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    std_fs::write(&from, pattern(2500)).unwrap();
    let files = (std_fs::File::open(&from).unwrap(), open(&to));
    let (source, target) = (fd(&files.0), fd(&files.1));
    let mut ring = IoUring::new(4).unwrap();
    let mut chunk = [0; 1024];
    let (mut reads, mut writes) = (Vec::new(), Vec::new());
    let mut copied = 0;
    loop {
        let Ret(count) = one(&mut ring, read(source, &mut chunk, copied)).await;
        reads.push(Ret(count));
        if count <= 0 {
            break;
        }
        let part = &chunk[..count as usize];
        writes.push(one(&mut ring, write(target, part, copied)).await);
        copied += count as u64;
    }
    t.note("the reads", reads);
    t.note("the writes", writes);
    let (original, copy) = (std_fs::read(&from).unwrap(), std_fs::read(&to));
    t.note("the copy is as the file", copy.map(|copy| copy == original));
}

/// A transfer that fails does so alone: in a batch for two files, the
/// writes to the one that is open to read fail, and the others complete.
async fn a_failure_on_one_file_leaves_the_other_alone(t: &mut Transcript) {
    let (kept, log) = (t.path("kept"), t.path("log"));
    std_fs::write(&kept, b"as it was").unwrap();
    let files = (std_fs::File::open(&kept).unwrap(), open(&log));
    let (ro, rw) = (fd(&files.0), fd(&files.1));
    let mut ring = IoUring::new(4).unwrap();
    let writes = [
        write(ro, b"one", 0),
        write(rw, b"one", 0),
        write(ro, b"two", 3),
        write(rw, b"two", 3),
    ];
    let written = batch(&mut ring, writes).await;
    t.note("writes to the one and the other in turns", written);
    t.note("the file open to read", std_fs::read(&kept).map(Bytes));
    t.note("the file open to write", std_fs::read(&log).map(Bytes));
}

/// The ring has hold of a file from the submit on: a program may close
/// each of its files as soon as the write to it is submitted, and the
/// writes complete.
async fn files_are_closed_once_their_writes_are_submitted(t: &mut Transcript) {
    let names = ["one", "two", "three"];
    let mut ring = IoUring::new(4).unwrap();
    let mut submitted = 0;
    for (name, n) in names.into_iter().zip(1..) {
        let file = open(&t.path(name));
        let entry = write(fd(&file), name.as_bytes(), 0).user_data(n);
        push(&mut ring, &entry);
        submitted += ring.submit().unwrap();
    }
    t.note("submitted, a write for each file", submitted);
    let done = reap(&mut ring, 3).await;
    t.note("the writes, with their files closed", in_order(done));
    let files = names.map(|name| std_fs::read(t.path(name)).map(Bytes));
    t.note("the files", files);
}

/// submit_and_wait(n) comes back when n completions are in the ring: the
/// whole batch is there to take, with no AsyncFd to wait on.
async fn submit_and_wait_for_a_batch_then_a_drain(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(8).unwrap();
    let data = pattern(8 * BLOCK);
    for entry in blocks(fd(&file), &data) {
        push(&mut ring, &entry);
    }
    t.note("submit_and_wait for eight", ring.submit_and_wait(8));
    let mut completions = ring.completion();
    completions.sync();
    let there: Vec<_> = completions.collect();
    let missing = 8 - there.len();
    t.note("the completions that are there", in_order(there));
    // A ring that did not wait has the rest to reap yet.
    reap(&mut ring, missing).await;
    let written = std_fs::read(&path);
    t.note("the file is the data", written.map(|file| file == data));
}

/// A program with no AsyncFd waits in submit_and_wait(1), takes whatever
/// has completed when it comes back, and goes round until it has it all.
async fn a_loop_that_waits_in_submit_and_wait(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(8).unwrap();
    let data = pattern(8 * BLOCK);
    for entry in blocks(fd(&file), &data) {
        push(&mut ring, &entry);
    }
    t.note("entries in the queue", ring.submission().len());
    let (mut done, mut submitted) = (Vec::new(), 0);
    while done.len() < 8 {
        submitted += ring.submit_and_wait(1).unwrap();
        let mut completions = ring.completion();
        completions.sync();
        done.extend(completions);
    }
    t.note("what the loop submitted", submitted);
    t.note("the writes", in_order(done));
    let written = std_fs::read(&path);
    t.note("the file is the data", written.map(|file| file == data));
}

/// A program with no AsyncFd, and no time to wait in the kernel, looks at
/// the completion queue now and then until it has all its work back.
async fn a_loop_that_looks_for_completions_now_and_then(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(8).unwrap();
    let data = pattern(8 * BLOCK);
    for entry in blocks(fd(&file), &data) {
        push(&mut ring, &entry);
    }
    t.note("submit", ring.submit());
    let mut done = Vec::new();
    loop {
        let mut completions = ring.completion();
        completions.sync();
        done.extend(completions);
        if done.len() == 8 {
            break;
        }
        settle().await;
    }
    t.note("the writes", in_order(done));
    let written = std_fs::read(&path);
    t.note("the file is the data", written.map(|file| file == data));
}

/// A program that must not keep its tasks waiting hands the ring to a
/// thread that may block, which waits in submit_and_wait for the batch
/// and takes its completions.
async fn a_thread_of_its_own_waits_on_the_ring(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    let pieces = [b"aaaa", b"bbbb", b"cccc", b"dddd"];
    for (piece, n) in pieces.into_iter().zip(0..) {
        push(&mut ring, &write(fd(&file), piece, 4 * n).user_data(n));
    }
    let wait = move || {
        let submitted = ring.submit_and_wait(4)?;
        let mut completions = ring.completion();
        completions.sync();
        io::Result::Ok((submitted, in_order(completions.collect())))
    };
    let waited = spawn_blocking(wait).await.unwrap();
    t.note("the thread, of its submit and what completed", waited);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// The example that the io-uring crate opens with: submit a read, wait
/// for it in submit_and_wait(1) and take the next completion. A new
/// handle on the queue shows what is in the ring, with no sync.
async fn the_completion_is_next_once_submit_and_wait_returns(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"hello").unwrap();
    let file = std_fs::File::open(&path).unwrap();
    let mut ring = IoUring::new(8).unwrap();
    let mut buf = [b'.'; 8];
    push(&mut ring, &read(fd(&file), &mut buf, 0).user_data(0x42));
    t.note("submit_and_wait", ring.submit_and_wait(1));
    let next = ring.completion().next();
    let found = next.map(|done| (done.user_data(), Ret(done.result())));
    // A ring that shows nothing has the read to reap yet.
    let missing = usize::from(found.is_none());
    t.note("the next completion, by user_data and result", found);
    reap(&mut ring, missing).await;
    t.note("the buffer", Bytes(buf));
}

/// A loop on an AsyncFd asks for the completion queue each time the ring
/// is readable: a new handle shows all that is in the ring by then, with
/// no sync.
async fn a_loop_that_takes_completions_without_a_sync(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    let pieces = [b"aaaa", b"bbbb", b"cccc", b"dddd"];
    for (piece, n) in pieces.into_iter().zip(0..) {
        push(&mut ring, &write(fd(&file), piece, 4 * n).user_data(n));
    }
    t.note("submit", ring.submit());
    let ready = waited_on(ring.as_raw_fd());
    let mut done = Vec::new();
    while done.len() < 4 {
        let mut guard = ready.readable().await.unwrap();
        done.extend(ring.completion());
        guard.clear_ready();
    }
    t.note("the writes", in_order(done));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A write is done by the time its completion is in the ring: the bytes
/// stay in the file when the ring is dropped with the completion in it.
async fn a_ring_dropped_with_a_write_not_reaped(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    push(&mut ring, &write(fd(&file), b"hello", 0));
    t.note("submit", ring.submit());
    completed(&ring).await;
    drop(ring);
    let left = std_fs::read(&path).map(Bytes);
    t.note("the file, with the ring dropped", left);
}

/// A read has filled its buffer by the time its completion is in the
/// ring, and a ring that is dropped with the completion in it takes
/// nothing back.
async fn a_ring_dropped_with_a_read_not_reaped(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"0123456789").unwrap();
    let file = std_fs::File::open(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [b'.'; 4];
    push(&mut ring, &read(fd(&file), &mut buf, 3));
    t.note("submit", ring.submit());
    completed(&ring).await;
    drop(ring);
    t.note("the buffer, with the ring dropped", Bytes(buf));
}

/// An entry is nothing to the kernel until it is submitted: a ring
/// dropped with entries still in its queue leaves their files as they
/// were.
async fn a_ring_dropped_with_entries_not_submitted(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    push(&mut ring, &write(fd(&file), b"hello", 0));
    t.note("entries in the queue", ring.submission().len());
    drop(ring);
    settle().await;
    let left = std_fs::read(&path).map(Bytes);
    t.note("the file, with the ring dropped", left);
}

/// A read at the end of a file comes to nothing, and the same read finds
/// what was appended since: that is how a reader follows a log.
async fn a_reader_follows_a_file_that_grows(t: &mut Transcript) {
    let path = t.path("log");
    let mut options = std_fs::OpenOptions::new();
    let mut log = options.append(true).create(true).open(&path).unwrap();
    let reader = std_fs::File::open(&path).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 16];
    let mut seen = 0;
    for appended in [&b""[..], b"one\n", b"", b"two\nthree\n"] {
        log.write_all(appended).unwrap();
        let Ret(count) = one(&mut ring, read(fd(&reader), &mut buf, seen)).await;
        let new = &buf[..count.max(0) as usize];
        seen += new.len() as u64;
        let label = format!("a read after {} more bytes", appended.len());
        t.note(&label, (Ret(count), Bytes(new)));
    }
}

/// A descriptor is of a file, not of its name: a log that is renamed
/// takes the writes that follow under its new name, and a file made
/// under the old name is another file.
async fn a_ring_writes_on_to_a_log_that_was_renamed(t: &mut Transcript) {
    let (name, old) = (t.path("log"), t.path("log.1"));
    let log = open(&name);
    let mut ring = IoUring::new(4).unwrap();
    let first = write(fd(&log), b"first\n", 0);
    t.note("write", one(&mut ring, first).await);
    t.note("rename", std_fs::rename(&name, &old));
    let second = write(fd(&log), b"second\n", 6);
    t.note("write on", one(&mut ring, second).await);
    let new = open(&name);
    let third = write(fd(&new), b"third\n", 0);
    t.note("write to a new log", one(&mut ring, third).await);
    t.note("the log that was renamed", std_fs::read(&old).map(Bytes));
    t.note("the new log", std_fs::read(&name).map(Bytes));
}

/// Futures that share a ring leave its completions to a driver, which
/// waits on the AsyncFd that the ring lives in and tells each future, by
/// the user_data, what its transfer came to.
async fn a_driver_tells_each_future_what_its_transfer_came_to(t: &mut Transcript) {
    let ring = waited_on(IoUring::new(8).unwrap());
    // Who to tell of each completion: its user_data is its place in here.
    let waiting: RefCell<Vec<Option<oneshot::Sender<i32>>>> = RefCell::default();
    let driver = async {
        loop {
            let mut guard = ring.readable().await.unwrap();
            // SAFETY: nothing but the driver takes from this ring.
            let mut completions = unsafe { ring.get_ref().completion_shared() };
            completions.sync();
            for done in completions {
                let tell = waiting.borrow_mut()[done.user_data() as usize].take();
                tell.unwrap().send(done.result()).unwrap();
            }
            guard.clear_ready();
        }
    };
    let submit = |entry: squeue::Entry| {
        let (tell, told) = oneshot::channel();
        let mut waiting = waiting.borrow_mut();
        let entry = entry.user_data(waiting.len() as u64);
        waiting.push(Some(tell));
        // SAFETY: the futures push in turns, and the records are static.
        unsafe { ring.get_ref().submission_shared().push(&entry).unwrap() };
        ring.get_ref().submit().unwrap();
        async move { Ret(told.await.unwrap()) }
    };
    let writer = |log: types::Fd| async move {
        let (mut results, mut end) = (Vec::new(), 0);
        for record in RECORDS {
            results.push(submit(write(log, record, end)).await);
            results.push(submit(fsync(log)).await);
            end += record.len() as u64;
        }
        results
    };
    let (left, right) = (t.path("left"), t.path("right"));
    let logs = (open(&left), open(&right));
    let writers = async { join!(writer(fd(&logs.0)), writer(fd(&logs.1))) };
    let (of_left, of_right) = select! {
        biased;
        done = writers => done,
        _ = driver => unreachable!("a driver goes on for good"),
    };
    t.note("the writes and fsyncs of one writer", of_left);
    t.note("those of the other", of_right);
    t.note("the log of the one", std_fs::read(&left).map(Bytes));
    t.note("the log of the other", std_fs::read(&right).map(Bytes));
}

cases!(
    a_batch_of_writes_is_read_back_by_a_batch_of_reads,
    a_batch_of_reads_finds_writes_that_were_not_reaped,
    a_file_is_filled_in_piece_by_piece,
    a_log_acknowledges_a_record_once_it_is_synced,
    a_log_links_each_write_to_its_fsync,
    a_log_is_read_back_by_a_new_ring,
    a_checkpoint_cuts_the_log_back,
    work_goes_through_a_small_ring_in_rounds,
    a_window_of_transfers_is_kept_in_flight,
    two_files_on_one_ring,
    a_file_is_copied_a_chunk_at_a_time,
    a_failure_on_one_file_leaves_the_other_alone,
    files_are_closed_once_their_writes_are_submitted,
    submit_and_wait_for_a_batch_then_a_drain,
    a_loop_that_waits_in_submit_and_wait,
    a_loop_that_looks_for_completions_now_and_then,
    a_thread_of_its_own_waits_on_the_ring,
    the_completion_is_next_once_submit_and_wait_returns,
    a_loop_that_takes_completions_without_a_sync,
    a_ring_dropped_with_a_write_not_reaped,
    a_ring_dropped_with_a_read_not_reaped,
    a_ring_dropped_with_entries_not_submitted,
    a_reader_follows_a_file_that_grows,
    a_ring_writes_on_to_a_log_that_was_renamed,
    a_driver_tells_each_future_what_its_transfer_came_to,
);
