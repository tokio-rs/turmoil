use super::io_uring::{opcode, squeue, types, IoUring};
use super::std_fs::File;
use super::*;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::FileExt;

/// The offset that stands for the position of the file: -1, as the kernel
/// reads it.
const POSITION: u64 = u64::MAX;

/// The greatest offset. Those above it are negative to the kernel.
const LAST: u64 = i64::MAX as u64;

/// What a read came to, and the bytes it read.
type Got = (Ret, Bytes<Vec<u8>>);

/// The descriptor of `file`, as an entry names it.
fn fd(file: &File) -> types::Fd {
    types::Fd(file.as_raw_fd())
}

/// A ring that makes one transfer at a time, and waits for what it comes
/// to. As with `std`, a transfer is at the position of the file unless it
/// is named for its offset.
trait Transfers {
    async fn read_at(&mut self, file: &File, len: usize, offset: u64) -> Got;
    async fn write_at(&mut self, file: &File, data: &[u8], offset: u64) -> Ret;

    async fn read(&mut self, file: &File, len: usize) -> Got {
        self.read_at(file, len, POSITION).await
    }

    async fn write(&mut self, file: &File, data: &[u8]) -> Ret {
        self.write_at(file, data, POSITION).await
    }
}

impl Transfers for IoUring {
    async fn read_at(&mut self, file: &File, len: usize, offset: u64) -> Got {
        let mut buf = vec![0; len];
        let read = opcode::Read::new(fd(file), buf.as_mut_ptr(), len as u32).offset(offset);
        let ret = results(self, &[read.build().user_data(1)]).await.remove(0);
        buf.truncate(ret.0.max(0) as usize);
        (ret, Bytes(buf))
    }

    async fn write_at(&mut self, file: &File, data: &[u8], offset: u64) -> Ret {
        let write = opcode::Write::new(fd(file), data.as_ptr(), data.len() as u32).offset(offset);
        results(self, &[write.build().user_data(1)]).await.remove(0)
    }
}

/// Submits `entry` and returns once the ring holds `count` completions,
/// none of which it reaps.
///
/// # Safety
///
/// The buffer of the entry has to stay alive, and in place, until its
/// completion is reaped.
async unsafe fn complete(ring: &mut IoUring, entry: &squeue::Entry, count: usize) {
    ring.submission().push(entry).unwrap();
    ring.submit().unwrap();
    let arrived = |ring: &mut IoUring| {
        let mut completions = ring.completion();
        completions.sync();
        completions.len()
    };
    while arrived(ring) < count {
        settle().await;
    }
}

/// Opens the file of the case to read and to write: at its end, wherever a
/// write is aimed, if it is to `append`.
fn open(t: &Transcript, append: bool) -> File {
    let mut options = std_fs::OpenOptions::new();
    let options = options.read(true).write(true).append(append);
    options.open(t.path("file")).unwrap()
}

/// The file of the case, which holds the ten digits, open to read and to
/// write.
fn digits(t: &Transcript) -> File {
    std_fs::write(t.path("file"), b"0123456789").unwrap();
    open(t, false)
}

/// The file of the case, which holds the ten digits, open to append.
fn appending(t: &Transcript) -> File {
    drop(digits(t));
    open(t, true)
}

/// Where the position of `file` is.
fn position(mut file: &File) -> io::Result<u64> {
    file.stream_position()
}

/// The next `N` bytes of `file`, as `std` reads them: from its position.
fn next<const N: usize>(mut file: &File) -> io::Result<Bytes<[u8; N]>> {
    let mut buf = [0; N];
    file.read_exact(&mut buf).map(|()| Bytes(buf))
}

/// What the file of the case holds.
fn held(t: &Transcript) -> io::Result<Bytes<Vec<u8>>> {
    std_fs::read(t.path("file")).map(Bytes)
}

/// A write at offset -1 goes where the position of the file is and leaves
/// the position at its end, so the next one follows it.
async fn writes_at_the_position_follow_one_another(t: &mut Transcript) {
    let file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("write AAA", ring.write(&file, b"AAA").await);
    t.note("position", position(&file));
    t.note("write BB", ring.write(&file, b"BB").await);
    t.note("position after both", position(&file));
    t.note("the file", held(t));
}

/// A read at offset -1 starts at the position and leaves it past what was
/// read. At the end of the file it reads nothing, and the position stays.
async fn reads_at_the_position_follow_one_another(t: &mut Transcript) {
    let file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("read 4", ring.read(&file, 4).await);
    t.note("position", position(&file));
    t.note("read 4 more", ring.read(&file, 4).await);
    t.note("read 4 with 2 left", ring.read(&file, 4).await);
    t.note("position at the end", position(&file));
    t.note("read 4 at the end", ring.read(&file, 4).await);
    t.note("position after that", position(&file));
}

/// A transfer at an offset of its own goes there, and leaves the position
/// to the transfers that go by it.
async fn a_transfer_at_an_offset_leaves_the_position(t: &mut Transcript) {
    let mut file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek to 3", file.seek(SeekFrom::Start(3)));
    t.note("read 4 at 6", ring.read_at(&file, 4, 6).await);
    t.note("write XY at 0", ring.write_at(&file, b"XY", 0).await);
    t.note("position", position(&file));
    t.note("read 4 at the position", ring.read(&file, 4).await);
    t.note("the file", held(t));
}

/// In a batch, the one transfer at the position moves it, and those at
/// offsets of their own do not.
async fn a_batch_with_one_transfer_at_the_position(t: &mut Transcript) {
    let mut file = digits(t);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek to 2", file.seek(SeekFrom::Start(2)));
    let mut buf = [0; 2];
    let here = opcode::Write::new(fd, b"AB".as_ptr(), 2).offset(POSITION);
    let there = opcode::Write::new(fd, b"YZ".as_ptr(), 2).offset(8);
    let read = opcode::Read::new(fd, buf.as_mut_ptr(), 2).offset(5);
    let (here, there, read) = (here.build(), there.build(), read.build());
    let entries = [here.user_data(1), there.user_data(2), read.user_data(3)];
    let done = results(&mut ring, &entries).await;
    t.note("write AB at the position, YZ at 8, and read 2 at 5", done);
    t.note("what was read", Bytes(buf));
    t.note("position", position(&file));
    t.note("the file", held(t));
}

/// What `std` reads, writes and seeks moves the position, and a transfer
/// of the ring at the position starts where that left it.
async fn the_ring_starts_where_std_left_the_position(t: &mut Transcript) {
    let mut file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("std reads 2", next::<2>(&file));
    t.note("the ring reads 2", ring.read(&file, 2).await);
    t.note("std writes ab", file.write_all(b"ab"));
    t.note("the ring writes cd", ring.write(&file, b"cd").await);
    t.note("std seeks to 1 from the end", file.seek(SeekFrom::End(-1)));
    t.note("the ring reads 4", ring.read(&file, 4).await);
    t.note("std seeks 8 back", file.seek(SeekFrom::Current(-8)));
    t.note("the ring reads 4 there", ring.read(&file, 4).await);
    t.note("the file", held(t));
}

/// A transfer of the ring at the position leaves it where `std` then
/// reads, writes and seeks from.
async fn std_starts_where_the_ring_left_the_position(t: &mut Transcript) {
    let mut file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("the ring reads 2", ring.read(&file, 2).await);
    t.note("std reads 2", next::<2>(&file));
    t.note("the ring writes ab", ring.write(&file, b"ab").await);
    t.note("std writes cd", file.write_all(b"cd"));
    t.note("the ring reads 1", ring.read(&file, 1).await);
    t.note("std seeks 2 back", file.seek(SeekFrom::Current(-2)));
    t.note("std reads 3", next::<3>(&file));
    t.note("the file", held(t));
}

/// An entry takes no position when it is made or pushed: a seek before the
/// submit moves where its transfer at the position goes.
async fn a_seek_before_the_submit_moves_a_pushed_transfer(t: &mut Transcript) {
    let mut file = digits(t);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let mut buf = [0; 4];
    let read = opcode::Read::new(fd, buf.as_mut_ptr(), 4).offset(POSITION);
    // SAFETY: `buf` is in place until the completion is reaped, below.
    unsafe { ring.submission().push(&read.build().user_data(1)).unwrap() };
    t.note("seek to 5 after the push", file.seek(SeekFrom::Start(5)));
    ring.submit().unwrap();
    let read = Ret(reap(&mut ring, 1).await[0].result());
    t.note("read 4 at the position", (read, Bytes(buf)));
    t.note("position", position(&file));
}

/// A clone of a file is a duplicate of its descriptor, which shares the
/// position. Another open of the file has a position of its own.
async fn a_duplicate_shares_the_position(t: &mut Transcript) {
    let file = digits(t);
    let (dup, again) = (file.try_clone().unwrap(), open(t, false));
    let mut ring = IoUring::new(4).unwrap();
    t.note("write AA", ring.write(&file, b"AA").await);
    t.note("write BB through a clone", ring.write(&dup, b"BB").await);
    t.note("write C through a new open", ring.write(&again, b"C").await);
    let positions = [position(&file), position(&dup), position(&again)];
    t.note("their positions", positions);
    t.note("the file", held(t));
}

/// The position is that of the open file: transfers at it through two
/// rings follow one another as those of one ring do.
async fn two_rings_share_the_position(t: &mut Transcript) {
    let file = digits(t);
    let (mut one, mut other) = (IoUring::new(4).unwrap(), IoUring::new(4).unwrap());
    t.note("read 3 through a ring", one.read(&file, 3).await);
    t.note("read 3 through another", other.read(&file, 3).await);
    t.note("write XY through the first", one.write(&file, b"XY").await);
    t.note("position", position(&file));
    t.note("the file", held(t));
}

/// Each open of a file has a position of its own: transfers at the
/// positions of two of them go in one batch, each by its own.
async fn each_open_of_a_file_has_its_position(t: &mut Transcript) {
    let (file, mut again) = (digits(t), open(t, false));
    let (fd, again_fd) = (fd(&file), fd(&again));
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek the second open to 7", again.seek(SeekFrom::Start(7)));
    let (mut first, mut second) = ([0; 4], [0; 4]);
    let read = opcode::Read::new(fd, first.as_mut_ptr(), 4).offset(POSITION);
    let other = opcode::Read::new(again_fd, second.as_mut_ptr(), 4).offset(POSITION);
    let entries = [read.build().user_data(1), other.build().user_data(2)];
    let done = results(&mut ring, &entries).await;
    t.note("read 4 at the position of each", done);
    t.note("what was read", (Bytes(first), Bytes(second)));
    t.note("their positions", [position(&file), position(&again)]);
}

/// The position may be past the end of the file. A read there reads
/// nothing and leaves it, and a write there leaves a hole that reads as
/// zeros.
async fn a_write_at_a_position_past_the_end_leaves_a_hole(t: &mut Transcript) {
    let mut file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek to 13", file.seek(SeekFrom::Start(13)));
    t.note("read 4 at the position", ring.read(&file, 4).await);
    t.note("position", position(&file));
    t.note("write XY at the position", ring.write(&file, b"XY").await);
    t.note("position after the write", position(&file));
    t.note("the file", held(t));
}

/// Truncating the file leaves the position where it was, which is then
/// past the end.
async fn a_truncation_leaves_the_position(t: &mut Transcript) {
    let file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("read 8 at the position", ring.read(&file, 8).await);
    t.note("truncate to 2", file.set_len(2));
    t.note("position", position(&file));
    t.note("read 4 at the position", ring.read(&file, 4).await);
    t.note("write Z at the position", ring.write(&file, b"Z").await);
    t.note("position after the write", position(&file));
    t.note("the file", held(t));
}

/// A transfer at the position that fails leaves the position: here, one
/// through a descriptor that is not open for it.
async fn a_transfer_that_fails_leaves_the_position(t: &mut Transcript) {
    drop(digits(t));
    let mut options = std_fs::OpenOptions::new();
    let mut reader = File::open(t.path("file")).unwrap();
    let mut writer = options.write(true).open(t.path("file")).unwrap();
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek the reader to 4", reader.seek(SeekFrom::Start(4)));
    t.note("seek the writer to 6", writer.seek(SeekFrom::Start(6)));
    t.note("write through the reader", ring.write(&reader, b"XX").await);
    t.note("read through the writer", ring.read(&writer, 2).await);
    t.note("their positions", [position(&reader), position(&writer)]);
    t.note("the file", held(t));
}

/// A transfer of no bytes at the position comes to nothing and leaves the
/// position, through a descriptor that appends as well.
async fn a_transfer_of_nothing_leaves_the_position(t: &mut Transcript) {
    let (mut file, end) = (digits(t), open(t, true));
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek to 4", file.seek(SeekFrom::Start(4)));
    t.note("read nothing", ring.read(&file, 0).await);
    t.note("write nothing", ring.write(&file, b"").await);
    t.note("position", position(&file));
    t.note("append nothing", ring.write(&end, b"").await);
    t.note("position of the descriptor that appends", position(&end));
    t.note("the file", held(t));
}

/// A descriptor open to append writes at the end of the file, whatever
/// offset a write is given, and such a write leaves the position. A read
/// goes by its offset.
async fn an_append_goes_to_the_end_whatever_its_offset(t: &mut Transcript) {
    let file = appending(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("position when opened", position(&file));
    t.note("write ab at 0", ring.write_at(&file, b"ab", 0).await);
    t.note("write cd at 3", ring.write_at(&file, b"cd", 3).await);
    t.note("write ef at 100", ring.write_at(&file, b"ef", 100).await);
    t.note("position", position(&file));
    t.note("read 4 at 8", ring.read_at(&file, 4, 8).await);
    t.note("the file", held(t));
}

/// A write at the position through a descriptor open to append goes to
/// the end as well, and leaves the position there, wherever it was.
async fn an_append_at_the_position_leaves_it_at_the_end(t: &mut Transcript) {
    let mut file = appending(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("read 3 at the position", ring.read(&file, 3).await);
    t.note("write ab at the position", ring.write(&file, b"ab").await);
    t.note("position", position(&file));
    t.note("read 3 at the position, the end", ring.read(&file, 3).await);
    t.note("seek to 3", file.seek(SeekFrom::Start(3)));
    t.note("write cd at the position", ring.write(&file, b"cd").await);
    t.note("position after that", position(&file));
    t.note("the file", held(t));
}

/// The end that an append goes to is the one the file has by then, which
/// another descriptor may have moved since the position was left there.
async fn an_append_goes_to_the_end_the_file_has_by_then(t: &mut Transcript) {
    let (file, other) = (appending(t), open(t, false));
    let mut ring = IoUring::new(4).unwrap();
    t.note("write ab at the position", ring.write(&file, b"ab").await);
    t.note("std writes XYZ at 12", other.write_all_at(b"XYZ", 12));
    t.note("write cd at the position", ring.write(&file, b"cd").await);
    t.note("position", position(&file));
    t.note("the file", held(t));
    t.note("std truncates the file to 4", other.set_len(4));
    t.note("write ef at the position", ring.write(&file, b"ef").await);
    t.note("position after that", position(&file));
    t.note("the file in the end", held(t));
}

/// The offset of an append is checked before it is ignored: a write that
/// could not end by the greatest offset is invalid, though it would have
/// gone to the end of the file.
async fn an_append_still_needs_a_valid_offset(t: &mut Transcript) {
    let file = appending(t);
    let mut ring = IoUring::new(4).unwrap();
    let writes: [(_, &[u8], _); 4] = [
        ("write a at 2^62", b"a", 1 << 62),
        ("write b at 1 before the greatest offset", b"b", LAST - 1),
        ("write cd there", b"cd", LAST - 1),
        ("write e at offset -2", b"e", POSITION - 1),
    ];
    for (label, data, offset) in writes {
        t.note(label, ring.write_at(&file, data, offset).await);
    }
    t.note("position", position(&file));
    t.note("the file", held(t));
}

/// Of the offsets that are negative to the kernel, only -1 stands for the
/// position: any other is invalid, for a read and for a write.
async fn no_other_negative_offset_is_the_position(t: &mut Transcript) {
    let mut file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek to 4", file.seek(SeekFrom::Start(4)));
    let offsets = [
        ("offset -2", POSITION - 1),
        ("1 past the greatest offset", LAST + 1),
    ];
    for (at, offset) in offsets {
        let read = ring.read_at(&file, 4, offset).await;
        t.note(&format!("read 4 at {at}"), read);
        let write = ring.write_at(&file, b"X", offset).await;
        t.note(&format!("write X at {at}"), write);
    }
    t.note("position", position(&file));
    t.note("read 4 at offset -1", ring.read(&file, 4).await);
    t.note("the file", held(t));
}

/// A transfer has to end by the greatest offset: one that would end past
/// it is invalid. A read that ends there reads nothing, as any read past
/// the end of the file.
async fn a_transfer_ends_by_the_greatest_offset(t: &mut Transcript) {
    let file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    let reads = [
        ("read 4 at 2^62", 1 << 62),
        ("read 4 at 4 before the greatest offset", LAST - 4),
        ("read 4 at 3 before it", LAST - 3),
        ("read 4 at the greatest offset", LAST),
    ];
    for (label, offset) in reads {
        t.note(label, ring.read_at(&file, 4, offset).await);
    }
    let write = ring.write_at(&file, b"X", LAST).await;
    t.note("write X at the greatest offset", write);
    let write = ring.write_at(&file, b"WXYZ", LAST - 2).await;
    t.note("write WXYZ at 2 before it", write);
    t.note("position", position(&file));
    t.note("the file", held(t));
}

/// A transfer of no bytes still needs a valid offset: at the greatest one
/// it comes to nothing, and at a negative one that is not -1 it is invalid.
async fn a_transfer_of_nothing_needs_a_valid_offset(t: &mut Transcript) {
    let file = digits(t);
    let mut ring = IoUring::new(4).unwrap();
    let offsets = [
        ("the greatest offset", LAST),
        ("1 past the greatest offset", LAST + 1),
        ("offset -2", POSITION - 1),
    ];
    for (at, offset) in offsets {
        let read = ring.read_at(&file, 0, offset).await.0;
        t.note(&format!("read nothing at {at}"), read);
        let write = ring.write_at(&file, b"", offset).await;
        t.note(&format!("write nothing at {at}"), write);
    }
}

/// The position can be the greatest offset, which is where the longest
/// file that tmpfs and XFS hold ends. No transfer at it goes further, and
/// that file is too big to append to.
async fn the_position_stops_at_the_greatest_offset(t: &mut Transcript) {
    let (mut file, end) = (digits(t), open(t, true));
    let mut ring = IoUring::new(4).unwrap();
    let seek = file.seek(SeekFrom::Start(LAST - 1));
    t.note("seek to 1 before the greatest offset", seek);
    t.note("write X at the position", ring.write(&file, b"X").await);
    t.note("position", position(&file));
    t.note("length of the file", file.metadata().map(|meta| meta.len()));
    t.note("write Y at the position", ring.write(&file, b"Y").await);
    t.note("read 1 at the position", ring.read(&file, 1).await);
    t.note("read nothing at the position", ring.read(&file, 0).await);
    t.note("append Z", ring.write(&end, b"Z").await);
    t.note("seek 1 back", file.seek(SeekFrom::Current(-1)));
    t.note("read 1 from there", ring.read(&file, 1).await);
    t.note("position in the end", position(&file));
    t.note("truncate to nothing", file.set_len(0));
}

/// A transfer at the position has moved it by the time the ring holds the
/// completion, reaped or not: `std` finds the position there, and the next
/// transfer starts there.
async fn the_position_moves_when_a_transfer_completes(t: &mut Transcript) {
    let file = digits(t);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let (mut first, mut second) = ([0; 2], [0; 2]);
    let read = opcode::Read::new(fd, first.as_mut_ptr(), 2).offset(POSITION);
    let then = opcode::Read::new(fd, second.as_mut_ptr(), 2).offset(POSITION);
    // SAFETY: the buffers are in place until both completions are reaped.
    unsafe { complete(&mut ring, &read.build().user_data(1), 1).await };
    t.note("position with a read of 2 complete", position(&file));
    // SAFETY: as above.
    unsafe { complete(&mut ring, &then.build().user_data(2), 2).await };
    t.note("position with another complete", position(&file));
    let mut done = reap(&mut ring, 2).await;
    done.sort_by_key(|completion| completion.user_data());
    let done = done.iter().map(|completion| Ret(completion.result()));
    t.note("the reads", done.collect::<Vec<_>>());
    t.note("what they read", (Bytes(first), Bytes(second)));
    t.note("position with both reaped", position(&file));
}

/// Reaping a completion moves nothing: a seek that follows a read at the
/// position holds, whenever the completion of the read is reaped.
async fn a_seek_after_a_read_holds_when_the_read_is_reaped(t: &mut Transcript) {
    let mut file = digits(t);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    t.note("seek to 4", file.seek(SeekFrom::Start(4)));
    let mut buf = [0; 2];
    let read = opcode::Read::new(fd, buf.as_mut_ptr(), 2).offset(POSITION);
    // SAFETY: `buf` is in place until the completion is reaped, below.
    unsafe { complete(&mut ring, &read.build().user_data(1), 1).await };
    t.note("seek to 0 after the read", file.seek(SeekFrom::Start(0)));
    let read = Ret(reap(&mut ring, 1).await[0].result());
    t.note("read 2 at the position", (read, Bytes(buf)));
    t.note("position with the read reaped", position(&file));
}

/// Transfers at the position that are linked run one after the other, so
/// that each starts where the one before it ended.
async fn linked_writes_at_the_position_follow_one_another(t: &mut Transcript) {
    let file = digits(t);
    let fd = fd(&file);
    let mut ring = IoUring::new(4).unwrap();
    let first = opcode::Write::new(fd, b"XX".as_ptr(), 2).offset(POSITION);
    let then = opcode::Write::new(fd, b"YYY".as_ptr(), 3).offset(POSITION);
    let first = first.build().user_data(1).flags(squeue::Flags::IO_LINK);
    let entries = [first, then.build().user_data(2)];
    let done = results(&mut ring, &entries).await;
    t.note("write XX, linked to a write of YYY", done);
    t.note("position", position(&file));
    t.note("the file", held(t));
}

cases!(
    writes_at_the_position_follow_one_another,
    reads_at_the_position_follow_one_another,
    a_transfer_at_an_offset_leaves_the_position,
    a_batch_with_one_transfer_at_the_position,
    the_ring_starts_where_std_left_the_position,
    std_starts_where_the_ring_left_the_position,
    a_seek_before_the_submit_moves_a_pushed_transfer,
    a_duplicate_shares_the_position,
    two_rings_share_the_position,
    each_open_of_a_file_has_its_position,
    a_write_at_a_position_past_the_end_leaves_a_hole,
    a_truncation_leaves_the_position,
    a_transfer_that_fails_leaves_the_position,
    a_transfer_of_nothing_leaves_the_position,
    an_append_goes_to_the_end_whatever_its_offset,
    an_append_at_the_position_leaves_it_at_the_end,
    an_append_goes_to_the_end_the_file_has_by_then,
    an_append_still_needs_a_valid_offset,
    no_other_negative_offset_is_the_position,
    a_transfer_ends_by_the_greatest_offset,
    a_transfer_of_nothing_needs_a_valid_offset,
    the_position_stops_at_the_greatest_offset,
    the_position_moves_when_a_transfer_completes,
    a_seek_after_a_read_holds_when_the_read_is_reaped,
    linked_writes_at_the_position_follow_one_another,
);
