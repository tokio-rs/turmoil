use super::io_uring::{opcode, squeue, types, IoUring};
use super::*;
use std::cell::Cell;
use std::io::{Read, Write};
use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::ptr;

/// The offset that stands for the position of the file: -1, to the kernel.
const POSITION: u64 = u64::MAX;

/// The last offset there is: to the kernel an offset is a signed number,
/// and so is the end of a transfer.
const LAST: u64 = i64::MAX as u64;

/// Many pages of the kernel, and of whatever a simulation keeps a file in.
const MIB: usize = 1 << 20;

/// A file that holds the ten digits.
fn digits(t: &Transcript) -> PathBuf {
    let path = t.path("file");
    std_fs::write(&path, b"0123456789").unwrap();
    path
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

/// Bytes that tell where in a file they belong: the pattern is as long as
/// a prime, so two pages are alike only if they are 251 pages apart, or a
/// multiple of that.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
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

/// Submits `entry` and returns with it under way.
fn submit(ring: &mut IoUring, entry: squeue::Entry) {
    // SAFETY: the caller keeps the buffer of the entry alive, and in
    // place, until the entry has completed.
    unsafe { ring.submission().push(&entry).unwrap() };
    ring.submit().unwrap();
}

/// Waits until `count` completions are in the ring, and leaves them there.
async fn completed(ring: &mut IoUring, count: usize) {
    let arrived = |ring: &mut IoUring| {
        let mut completions = ring.completion();
        completions.sync();
        completions.len()
    };
    // Not by waiting for the ring to be readable: with completions left
    // in it, Tokio waits for the next one and the simulation does not.
    while arrived(ring) < count {
        settle().await;
    }
}

/// Reaps the `count` completions that the ring is to have. Returns what
/// each came to, in the order of their `user_data`.
async fn reaped(ring: &mut IoUring, count: usize) -> Vec<Ret> {
    let mut reaped = reap(ring, count).await;
    reaped.sort_by_key(|completion| completion.user_data());
    let results = reaped.iter().map(|completion| completion.result());
    results.map(Ret).collect()
}

/// What a ring writes to a file is there for the ring to read back, and
/// for anyone else who reads the file.
async fn a_write_is_read_back(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    t.note("write", one(&mut ring, write(fd, b"hello", 0)).await);
    let mut buf = [0; 5];
    t.note("read", one(&mut ring, read(fd, &mut buf, 0)).await);
    t.note("what was read", Bytes(buf));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A transfer starts at its offset, or at the start of the file when it
/// names none, and leaves every other byte as it was.
async fn a_transfer_starts_at_its_offset(t: &mut Transcript) {
    let path = digits(t);
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let (mut at, mut unset) = ([0; 4], [0; 4]);
    let plain = opcode::Read::new(fd, unset.as_mut_ptr(), 4).build();
    let reads = batch(&mut ring, [read(fd, &mut at, 3), plain]).await;
    t.note("read at 3, and with no offset", reads);
    t.note("what they read", (Bytes(at), Bytes(unset)));
    t.note("write at 6", one(&mut ring, write(fd, b"ab", 6)).await);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// An offset is as wide as a file can be long: a write past four
/// gigabytes lands there, not where the low half of its offset points.
async fn an_offset_past_four_gigabytes(t: &mut Transcript) {
    let file = open(&digits(t));
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let far = (1 << 32) + 3;
    let wrote = one(&mut ring, write(fd, b"ab", far)).await;
    t.note("write at four gigabytes and 3", wrote);
    let len = file.metadata().map(|meta| meta.len());
    t.note("the length of the file", len);
    let (mut low, mut high) = ([b'.'; 6], [b'.'; 6]);
    let reads = [read(fd, &mut low, 1), read(fd, &mut high, far - 2)];
    let reads = batch(&mut ring, reads).await;
    t.note("read at 1, and at four gigabytes and 1", reads);
    t.note("what they read", (Bytes(low), Bytes(high)));
}

/// A read that starts in the file and ends past it reads the bytes there
/// are, and leaves the rest of its buffer alone.
async fn a_read_across_the_end_is_short(t: &mut Transcript) {
    let file = std_fs::File::open(digits(t)).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [b'.'; 8];
    let short = one(&mut ring, read(fd(&file), &mut buf, 6)).await;
    t.note("read eight at 6", short);
    t.note("the buffer", Bytes(buf));
}

/// A read at the end of a file, or anywhere past it, reads nothing. That
/// is no error, and the buffer is left alone.
async fn a_read_past_the_end_reads_nothing(t: &mut Transcript) {
    let file = std_fs::File::open(digits(t)).unwrap();
    let empty = open(&t.path("empty"));
    let (fd, empty) = (fd(&file), fd(&empty));
    let mut ring = IoUring::new(4).unwrap();
    let mut bufs = [[b'.'; 4]; 4];
    let [at, past, far, none] = &mut bufs;
    let reads = [read(fd, at, 10), read(fd, past, 11), read(fd, far, 1 << 40)];
    let reads = batch(&mut ring, reads).await;
    t.note("read at the end, past it and far past it", reads);
    let of_none = one(&mut ring, read(empty, none, 0)).await;
    t.note("read an empty file", of_none);
    t.note("the buffers", bufs.map(Bytes));
}

/// A transfer of no bytes comes to nothing, wherever it is aimed. It needs
/// no buffer, and a write of nothing past the end leaves the file as it is.
async fn an_empty_transfer_moves_nothing(t: &mut Transcript) {
    let path = digits(t);
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let inside = [read(fd, &mut [], 3), write(fd, &[], 3)];
    t.note("read and write at 3", batch(&mut ring, inside).await);
    let past = [read(fd, &mut [], 100), write(fd, &[], 100)];
    t.note("past the end", batch(&mut ring, past).await);
    let get = opcode::Read::new(fd, ptr::null_mut(), 0).build();
    let put = opcode::Write::new(fd, ptr::null(), 0).build();
    t.note("with no buffer", batch(&mut ring, [get, put]).await);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A transfer of no bytes still needs a descriptor that is open for it.
/// What the descriptor is of does not matter: a directory reads as nothing.
async fn an_empty_transfer_needs_its_descriptor(t: &mut Transcript) {
    let path = digits(t);
    let dir = std_fs::File::open(t.root()).unwrap();
    let reader = std_fs::File::open(&path).unwrap();
    let mut options = std_fs::OpenOptions::new();
    let writer = options.write(true).open(&path).unwrap();
    let (dir, ro, wo) = (fd(&dir), fd(&reader), fd(&writer));
    let mut ring = IoUring::new(4).unwrap();
    let of_dir = [read(dir, &mut [], 0), read(dir, &mut [], POSITION)];
    let of_dir = batch(&mut ring, of_dir).await;
    t.note("read a directory, at 0 and at its position", of_dir);
    let fits = one(&mut ring, write(wo, &[], 0)).await;
    t.note("write to what is open to write", fits);
    let unread = one(&mut ring, read(wo, &mut [], 0)).await;
    t.note("read what is open to write", unread);
    let unwritten = one(&mut ring, write(ro, &[], 0)).await;
    t.note("write to what is open to read", unwritten);
    let closed = types::Fd(-1);
    let of_none = [read(closed, &mut [], 0), write(closed, &[], 0)];
    let of_none = batch(&mut ring, of_none).await;
    t.note("read and write what is not open", of_none);
}

/// To the kernel an offset is a signed number, and one below zero is
/// invalid even for a transfer of no bytes. Only -1 is taken: the position.
async fn an_offset_below_zero_is_invalid(t: &mut Transcript) {
    let path = digits(t);
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let (low, lowest) = (u64::MAX - 1, LAST + 1);
    let mut bufs = [[b'.'; 4]; 2];
    let [a, b] = &mut bufs;
    let reads = batch(&mut ring, [read(fd, a, low), read(fd, b, lowest)]).await;
    t.note("read at -2, and at the lowest offset", reads);
    let writes = [write(fd, b"ab", low), write(fd, b"ab", lowest)];
    t.note("write there", batch(&mut ring, writes).await);
    let reads = [read(fd, &mut [], low), read(fd, &mut [], lowest)];
    t.note("read nothing there", batch(&mut ring, reads).await);
    let writes = [write(fd, &[], low), write(fd, &[], lowest)];
    t.note("write nothing there", batch(&mut ring, writes).await);
    let here = [read(fd, &mut [], POSITION), write(fd, &[], POSITION)];
    t.note("read and write nothing at -1", batch(&mut ring, here).await);
    t.note("the buffers", bufs.map(Bytes));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A transfer may end at the last offset and no further: one that would
/// is invalid, whatever is at its start, and wherever it would have gone.
async fn transfers_past_the_last_offset(t: &mut Transcript) {
    let path = digits(t);
    let dir = std_fs::File::open(t.root()).unwrap();
    let file = open(&path);
    let mut options = std_fs::OpenOptions::new();
    let log = options.append(true).open(&path).unwrap();
    let (dir, fd, log) = (fd(&dir), fd(&file), fd(&log));
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [b'.'; 4];
    let read_to = one(&mut ring, read(fd, &mut buf, LAST - 4)).await;
    t.note("read four that end at the last offset", read_to);
    let read_past = one(&mut ring, read(fd, &mut buf, LAST - 3)).await;
    t.note("read four that end past it", read_past);
    let read_dir = one(&mut ring, read(dir, &mut buf, LAST - 3)).await;
    t.note("read as much of a directory", read_dir);
    let write_at = one(&mut ring, write(fd, b"a", LAST)).await;
    t.note("write a byte at it", write_at);
    let append = one(&mut ring, write(log, b"ab", LAST - 1)).await;
    t.note("write two that end past it, to append", append);
    let nothing = [read(fd, &mut [], LAST), write(fd, &[], LAST)];
    let nothing = batch(&mut ring, nothing).await;
    t.note("read and write nothing at it", nothing);
    t.note("the buffer", Bytes(buf));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A write past the end makes the file as long as it has to be. What lies
/// between the old end and the write reads as zeros.
async fn a_write_past_the_end_leaves_a_hole(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"abc").unwrap();
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    t.note("write at 8", one(&mut ring, write(fd, b"XY", 8)).await);
    let mut buf = [b'.'; 16];
    let across = one(&mut ring, read(fd, &mut buf, 1)).await;
    t.note("read sixteen at 1", across);
    t.note("the buffer", Bytes(buf));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A write that ends past the end of the file makes the file longer,
/// whether it starts inside the file or right at its end.
async fn a_write_across_the_end_extends_the_file(t: &mut Transcript) {
    let path = digits(t);
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let across = one(&mut ring, write(fd, b"abcd", 8)).await;
    t.note("write four at 8", across);
    t.note("the file", std_fs::read(&path).map(Bytes));
    let behind = one(&mut ring, write(fd, b"!", 12)).await;
    t.note("write at the end", behind);
    t.note("the file then", std_fs::read(&path).map(Bytes));
}

/// A hole is as long as it has to be: a write a megabyte past the end
/// leaves a megabyte that reads as zeros.
async fn a_hole_of_a_megabyte(t: &mut Transcript) {
    let path = t.path("file");
    std_fs::write(&path, b"start").unwrap();
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let end = MIB as u64 + 5;
    let far = one(&mut ring, write(fd, b"end", end)).await;
    t.note("write a megabyte past the end", far);
    let len = file.metadata().map(|meta| meta.len());
    t.note("the length of the file", len);
    let (mut head, mut tail) = ([b'.'; 8], [b'.'; 8]);
    let reads = [read(fd, &mut head, 3), read(fd, &mut tail, end - 5)];
    let reads = batch(&mut ring, reads).await;
    t.note("read into the hole, and out of it", reads);
    t.note("what they read", (Bytes(head), Bytes(tail)));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A file takes a megabyte in one write and gives it back in one read: a
/// transfer is not cut short before the end of the file.
async fn a_megabyte_moves_in_one_transfer(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let data = pattern(MIB + 5);
    t.note("write", one(&mut ring, write(fd, &data, 0)).await);
    let mut back = vec![0; 2 * MIB];
    let read_back = one(&mut ring, read(fd, &mut back, 0)).await;
    t.note("read into two megabytes", read_back);
    t.note("it read what was written", back[..data.len()] == data);
    let mut part = vec![0; MIB / 2];
    let read_part = one(&mut ring, read(fd, &mut part, 250_000)).await;
    t.note("read half a megabyte at 250000", read_part);
    t.note("it read that part", part == data[250_000..][..part.len()]);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// Transfers submitted together that keep to bytes of their own all
/// complete, each as it would alone. One that fails takes no other along.
async fn transfers_of_one_batch_each_complete(t: &mut Transcript) {
    let path = digits(t);
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(16).unwrap();
    let mut buf = [b'.'; 10];
    let bytes = buf.chunks_mut(1).zip((0..10).rev());
    let reads = bytes.map(|(byte, at)| read(fd, byte, at));
    let reads = batch(&mut ring, reads).await;
    t.note("ten reads of a byte, the last byte first", reads);
    t.note("what they read", Bytes(buf));
    let (mut six, mut eight) = ([0; 2], [0; 2]);
    let writes = [write(fd, b"ab", 0), write(fd, b"cd", 2), write(fd, b"e", 4)];
    let reads = [read(fd, &mut six, 6), read(fd, &mut eight, 8)];
    let lost = [write(types::Fd(-1), b"xy", 0)];
    let mixed = writes.into_iter().chain(reads).chain(lost);
    let mixed = batch(&mut ring, mixed).await;
    t.note("writes, reads, and a write to no descriptor", mixed);
    t.note("what the reads read", (Bytes(six), Bytes(eight)));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A descriptor that is not open is a bad descriptor, whatever is asked
/// of it.
async fn a_bad_descriptor(t: &mut Transcript) {
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [b'.'; 4];
    let (none, past) = (types::Fd(-1), types::Fd(i32::MAX));
    let sync = opcode::Fsync::new(none).build();
    let entries = [read(none, &mut buf, 0), write(none, b"ab", 0), sync];
    t.note("read, write and fsync -1", batch(&mut ring, entries).await);
    let entries = [read(past, &mut buf, 0), write(past, b"ab", 0)];
    let entries = batch(&mut ring, entries).await;
    t.note("read and write a number past any descriptor", entries);
    t.note("the buffer", Bytes(buf));
}

/// A descriptor is looked up when its transfer is submitted. One that was
/// closed before that is a bad descriptor, and the file stays as it was.
async fn a_descriptor_closed_before_the_submit(t: &mut Transcript) {
    let path = digits(t);
    // The ring comes first: a descriptor opened after the file is closed
    // would take its number.
    let mut ring = IoUring::new(4).unwrap();
    let file = open(&path);
    let mut buf = [b'.'; 4];
    let entries = [write(fd(&file), b"ab", 0), read(fd(&file), &mut buf, 0)];
    drop(file);
    t.note("write and read", batch(&mut ring, entries).await);
    t.note("the buffer", Bytes(buf));
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A transfer holds on to its file from the submit on: closing the
/// descriptor after that does not stop it.
async fn a_descriptor_closed_after_the_submit(t: &mut Transcript) {
    let path = digits(t);
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    submit(&mut ring, write(fd(&file), b"ab", 0));
    drop(file);
    let wrote = reaped(&mut ring, 1).await;
    t.note("the write, reaped with its descriptor closed", wrote);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A descriptor that is closed leaves its number to the next one opened,
/// and an entry holds no more than the number: a write made for the first
/// file lands in the second.
async fn a_descriptor_number_opened_again(t: &mut Transcript) {
    let (first, second) = (t.path("first"), t.path("second"));
    // The ring comes first: it takes a number too.
    let mut ring = IoUring::new(4).unwrap();
    let file = open(&first);
    let number = fd(&file);
    let entry = write(number, b"hello", 0);
    drop(file);
    let file = open(&second);
    let taken = file.as_raw_fd() == number.0;
    t.note("the second file takes the number of the first", taken);
    t.note("the write made for the first", one(&mut ring, entry).await);
    t.note("the first file", std_fs::read(&first).map(Bytes));
    t.note("the second file", std_fs::read(&second).map(Bytes));
}

/// A descriptor that is not open for a transfer is a bad descriptor for
/// it, and that is found before the transfer is looked at.
async fn a_descriptor_of_the_wrong_mode(t: &mut Transcript) {
    let path = digits(t);
    let reader = std_fs::File::open(&path).unwrap();
    let mut options = std_fs::OpenOptions::new();
    let writer = options.write(true).open(&path).unwrap();
    let (ro, wo) = (fd(&reader), fd(&writer));
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [b'.'; 4];
    let unwritten = one(&mut ring, write(ro, b"ab", 0)).await;
    t.note("write to what is open to read", unwritten);
    let unread = one(&mut ring, read(wo, &mut buf, 0)).await;
    t.note("read what is open to write", unread);
    let invalid = one(&mut ring, read(wo, &mut buf, LAST + 1)).await;
    t.note("read it at an offset below zero", invalid);
    t.note("the buffer", Bytes(buf));
    t.note("the file", std_fs::read(&path).map(Bytes));
    let fitting = [write(wo, b"ab", 0), read(ro, &mut buf, 4)];
    let fitting = batch(&mut ring, fitting).await;
    t.note("write and read what each is open for", fitting);
    t.note("the buffer then", Bytes(buf));
    t.note("the file then", std_fs::read(&path).map(Bytes));
}

/// A directory has no bytes to read, and no descriptor of one is open to
/// write. It can be synced.
async fn a_directory(t: &mut Transcript) {
    let dir = std_fs::File::open(t.root()).unwrap();
    let fd = fd(&dir);
    let mut ring = IoUring::new(4).unwrap();
    let (mut at, mut here) = ([b'.'; 4], [b'.'; 4]);
    let reads = [read(fd, &mut at, 0), read(fd, &mut here, POSITION)];
    let reads = batch(&mut ring, reads).await;
    t.note("read at 0, and at the position", reads);
    t.note("the buffers", (Bytes(at), Bytes(here)));
    t.note("write", one(&mut ring, write(fd, b"ab", 0)).await);
    let sync = opcode::Fsync::new(fd).build();
    t.note("fsync", one(&mut ring, sync).await);
}

/// A write is in the file by the time its completion is in the ring:
/// nobody has to reap it first.
async fn a_write_is_in_the_file_once_it_completes(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    submit(&mut ring, write(fd(&file), b"hello", 0));
    completed(&mut ring, 1).await;
    let before = std_fs::read(&path).map(Bytes);
    t.note("the file, with the write complete", before);
    t.note("the write, reaped", reaped(&mut ring, 1).await);
    t.note("the file then", std_fs::read(&path).map(Bytes));
}

/// A write has taken its bytes by the time its completion is in the
/// ring: what its buffer holds after that is no part of it.
async fn a_write_has_its_bytes_once_it_completes(t: &mut Transcript) {
    let path = t.path("file");
    let file = open(&path);
    let mut ring = IoUring::new(4).unwrap();
    // A buffer to change while a ring may yet read from it.
    let buf = Cell::new(*b"hello");
    let entry = opcode::Write::new(fd(&file), buf.as_ptr().cast(), 5);
    submit(&mut ring, entry.build());
    completed(&mut ring, 1).await;
    buf.set(*b"HELLO");
    let wrote = reaped(&mut ring, 1).await;
    t.note("the write, reaped with its buffer changed", wrote);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// A read has filled its buffer by the time its completion is in the
/// ring: nobody has to reap it first.
async fn a_read_fills_its_buffer_once_it_completes(t: &mut Transcript) {
    let file = std_fs::File::open(digits(t)).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    // A buffer to look at while a ring may yet write to it.
    let buf = Cell::new([b'.'; 4]);
    let entry = opcode::Read::new(fd(&file), buf.as_ptr().cast(), 4);
    submit(&mut ring, entry.offset(3).build());
    completed(&mut ring, 1).await;
    t.note("the buffer, with the read complete", Bytes(buf.get()));
    t.note("the read, reaped", reaped(&mut ring, 1).await);
    t.note("the buffer then", Bytes(buf.get()));
}

/// A transfer finds what the transfers that completed before it was
/// submitted have done, whether they were reaped or not.
async fn a_transfer_finds_what_completed_before_it(t: &mut Transcript) {
    let path = digits(t);
    let file = open(&path);
    let fd = fd(&file);
    let mut ring = IoUring::new(16).unwrap();
    let letters = b"abcdefghij";
    let mut found = [b'.'; 10];
    let slots = found.chunks_mut(1).zip(letters.chunks(1));
    let mut count = 0;
    for ((slot, letter), at) in slots.zip(0..) {
        for entry in [write(fd, letter, at), read(fd, slot, at)] {
            count += 1;
            submit(&mut ring, entry.user_data(count as u64));
            completed(&mut ring, count).await;
        }
    }
    let results = reaped(&mut ring, count).await;
    t.note("ten times a write of a byte, then a read of it", results);
    t.note("each read found the write before it", found == *letters);
    t.note("the file", std_fs::read(&path).map(Bytes));
}

/// The ring and `std` work on one file, and each reads what the other
/// wrote. A transfer with an offset of its own leaves `std` its position.
async fn the_ring_and_std_share_the_file(t: &mut Transcript) {
    let mut file = open(&t.path("file"));
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    t.note("std writes", file.write_all(b"hello"));
    let mut buf = [0; 5];
    let back = one(&mut ring, read(fd, &mut buf, 0)).await;
    t.note("the ring reads", back);
    t.note("what it read", Bytes(buf));
    let behind = one(&mut ring, write(fd, b", world", 5)).await;
    t.note("the ring writes behind it", behind);
    let mut rest = Vec::new();
    let more = file.read_to_end(&mut rest);
    t.note("std reads on", more.map(|_| Bytes(&rest)));
}

cases!(
    a_write_is_read_back,
    a_transfer_starts_at_its_offset,
    an_offset_past_four_gigabytes,
    a_read_across_the_end_is_short,
    a_read_past_the_end_reads_nothing,
    an_empty_transfer_moves_nothing,
    an_empty_transfer_needs_its_descriptor,
    an_offset_below_zero_is_invalid,
    transfers_past_the_last_offset,
    a_write_past_the_end_leaves_a_hole,
    a_write_across_the_end_extends_the_file,
    a_hole_of_a_megabyte,
    a_megabyte_moves_in_one_transfer,
    transfers_of_one_batch_each_complete,
    a_bad_descriptor,
    a_descriptor_closed_before_the_submit,
    a_descriptor_closed_after_the_submit,
    a_descriptor_number_opened_again,
    a_descriptor_of_the_wrong_mode,
    a_directory,
    a_write_is_in_the_file_once_it_completes,
    a_write_has_its_bytes_once_it_completes,
    a_read_fills_its_buffer_once_it_completes,
    a_transfer_finds_what_completed_before_it,
    the_ring_and_std_share_the_file,
);
