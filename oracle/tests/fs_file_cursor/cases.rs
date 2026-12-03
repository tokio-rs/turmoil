use super::*;
use std::future::poll_fn;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use tokio::io::{AsyncReadExt, AsyncSeek, AsyncSeekExt, AsyncWriteExt};
use tokio_test::task;

/// A file that holds the ten digits.
async fn digits(t: &Transcript) -> PathBuf {
    let path = t.path("file");
    fs::write(&path, b"0123456789").await.unwrap();
    path
}

/// Opens the file at `path` to read and to write.
async fn open_both(path: &Path) -> fs::File {
    let mut options = fs::File::options();
    options.read(true).write(true).open(path).await.unwrap()
}

/// Opens the file at `path` to append.
async fn open_to_append(path: &Path) -> fs::File {
    let mut options = fs::File::options();
    options.append(true).open(path).await.unwrap()
}

/// The next `N` bytes of `file`, which moves its cursor past them.
async fn next<const N: usize>(file: &mut fs::File) -> io::Result<Bytes<[u8; N]>> {
    let mut buf = [0; N];
    let read = file.read_exact(&mut buf).await;
    read.map(|_| Bytes(buf))
}

/// What `file` holds from its cursor to its end.
async fn rest(file: &mut fs::File) -> io::Result<Bytes<Vec<u8>>> {
    let mut rest = Vec::new();
    let read = file.read_to_end(&mut rest).await;
    read.map(|_| Bytes(rest))
}

/// A seek from the start goes to that offset, wherever the cursor was, and
/// tells it. `rewind` is a seek to the start.
async fn a_seek_from_the_start(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("seek to 6", file.seek(SeekFrom::Start(6)).await);
    t.note("read two bytes", next::<2>(&mut file).await);
    t.note("seek to 3", file.seek(SeekFrom::Start(3)).await);
    t.note("read two bytes there", next::<2>(&mut file).await);
    t.note("rewind", file.rewind().await);
    t.note("read to the end", rest(&mut file).await);
}

/// A seek from the cursor counts from where the last read or seek left it,
/// forward or back. By nothing, it tells where the cursor is, as
/// `stream_position` does.
async fn a_seek_from_the_cursor(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("read two bytes", next::<2>(&mut file).await);
    t.note("seek three on", file.seek(SeekFrom::Current(3)).await);
    t.note("read two bytes there", next::<2>(&mut file).await);
    t.note("seek four back", file.seek(SeekFrom::Current(-4)).await);
    t.note("read two bytes from there", next::<2>(&mut file).await);
    t.note("seek by nothing", file.seek(SeekFrom::Current(0)).await);
    t.note("stream_position", file.stream_position().await);
}

/// A seek from the end counts from the end that the file has by then, which
/// another handle may have moved since the file was opened.
async fn a_seek_from_the_end(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("three before the end", file.seek(SeekFrom::End(-3)).await);
    t.note("read to the end", rest(&mut file).await);
    t.note("the end", file.seek(SeekFrom::End(0)).await);
    t.note("ten before the end", file.seek(SeekFrom::End(-10)).await);
    let mut other = open_to_append(&path).await;
    other.write_all(b"ab").await.unwrap();
    other.flush().await.unwrap();
    let longer = file.seek(SeekFrom::End(-3)).await;
    t.note("three before the end of a longer file", longer);
    t.note("read to that end", rest(&mut file).await);
    fs::write(&path, b"xyz").await.unwrap();
    let shorter = file.seek(SeekFrom::End(0)).await;
    t.note("the end of a shorter file", shorter);
}

/// A seek to before the start fails as an invalid argument, and so does one
/// to an offset that no signed number holds. Neither moves the cursor.
async fn a_seek_that_fails_moves_nothing(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("seek to 3", file.seek(SeekFrom::Start(3)).await);
    let seeks = [
        ("four back from there", SeekFrom::Current(-4)),
        ("eleven back from the end", SeekFrom::End(-11)),
        ("as far back as an offset goes", SeekFrom::Current(i64::MIN)),
        ("as far on as an offset goes", SeekFrom::Current(i64::MAX)),
        ("as far on from the end", SeekFrom::End(i64::MAX)),
        ("to one past the greatest offset", SeekFrom::Start(1 << 63)),
        ("to the greatest number", SeekFrom::Start(u64::MAX)),
    ];
    for (label, seek) in seeks {
        t.note(label, file.seek(seek).await);
    }
    t.note("the cursor", file.stream_position().await);
    t.note("read two bytes", next::<2>(&mut file).await);
}

/// A seek past the end is no error and makes the file no longer: there is
/// nothing to read there. A write there makes the file end where the write
/// does, and what lies between the old end and the write reads as zeros.
async fn a_write_past_the_end_leaves_a_hole(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_both(&path).await;
    t.note("seek past the end", file.seek(SeekFrom::End(4)).await);
    t.note("read there", rest(&mut file).await);
    let meta = file.metadata().await;
    t.note("the length of the file", meta.map(|meta| meta.len()));
    t.note("write there", file.write_all(b"ab").await);
    t.note("the cursor", file.stream_position().await);
    t.note("seek into the hole", file.seek(SeekFrom::Start(12)).await);
    t.note("read from there", rest(&mut file).await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// The cursor starts at zero and ends where the last read or write did: a
/// read moves it by what was read, even one that fails for want of more, and
/// a write by what was written.
async fn the_cursor_follows_reads_and_writes(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_both(&path).await;
    t.note("at first", file.stream_position().await);
    t.note("read four bytes", next::<4>(&mut file).await);
    t.note("after the read", file.stream_position().await);
    t.note("write two bytes", file.write_all(b"ab").await);
    t.note("after the write", file.stream_position().await);
    t.note("read eight of the four left", next::<8>(&mut file).await);
    t.note("after that", file.stream_position().await);
    t.note("read at the end", file.read(&mut [0; 4]).await);
    t.note("after the read at the end", file.stream_position().await);
}

/// A seek waits for the write before it. With no flush, the cursor is past
/// what was written and the end of the file is where the write ended.
async fn a_seek_waits_for_the_write_before_it(t: &mut Transcript) {
    let mut file = fs::File::create_new(t.path("file")).await.unwrap();
    t.note("write", file.write_all(b"hello").await);
    t.note("the cursor", file.stream_position().await);
    t.note("write more", file.write_all(b", world").await);
    t.note("seek to the end", file.seek(SeekFrom::End(0)).await);
    t.note("write again", file.write_all(b"!").await);
    t.note("rewind", file.rewind().await);
    t.note("read", rest(&mut file).await);
}

/// A read or a write that the file is not open for fails, and leaves the
/// cursor where it was.
async fn a_read_or_a_write_that_fails_leaves_the_cursor(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("seek, open to read", file.seek(SeekFrom::Start(3)).await);
    // Tokio tells of the write when it is flushed: `fs_file_rw` has which of
    // the two fails where.
    let written = file.write_all(b"ab").await;
    t.note("write and flush", written.and(file.flush().await));
    t.note("the cursor", file.stream_position().await);
    let mut file = fs::File::options().write(true).open(&path).await.unwrap();
    t.note("seek, open to write", file.seek(SeekFrom::Start(3)).await);
    t.note("read", file.read(&mut [0; 4]).await);
    t.note("the cursor then", file.stream_position().await);
}

/// A file open to append starts with its cursor at zero and writes at the
/// end, wherever the cursor is. The write leaves the cursor at the new end.
async fn an_append_lands_at_the_end_wherever_the_cursor_is(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_to_append(&path).await;
    t.note("the cursor at first", file.stream_position().await);
    t.note("write", file.write_all(b"ab").await);
    t.note("the cursor after the write", file.stream_position().await);
    t.note("seek", file.seek(SeekFrom::Start(3)).await);
    t.note("write there", file.write_all(b"cd").await);
    t.note("the cursor after that", file.stream_position().await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// An append goes to the end that the file has when it is written: past what
/// another handle added since, and back where `set_len` cut the file short.
async fn an_append_lands_at_the_end_as_it_is_now(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_to_append(&path).await;
    let mut other = open_to_append(&path).await;
    other.write_all(b"ab").await.unwrap();
    other.flush().await.unwrap();
    t.note("write once the file is longer", file.write_all(b"cd").await);
    t.note("the cursor", file.stream_position().await);
    t.note("set_len", file.set_len(3).await);
    t.note("the cursor after set_len", file.stream_position().await);
    t.note("write once it is cut short", file.write_all(b"ef").await);
    t.note("the cursor after that", file.stream_position().await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A file open to read and to append reads at its cursor and writes at the
/// end. The write moves the cursor to the end, so the read after it finds
/// nothing.
async fn a_file_that_reads_and_appends(t: &mut Transcript) {
    let path = digits(t).await;
    let mut options = fs::File::options();
    let mut file = options.read(true).append(true).open(&path).await.unwrap();
    t.note("read two bytes", next::<2>(&mut file).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("the cursor", file.stream_position().await);
    t.note("read on", rest(&mut file).await);
    t.note("seek back", file.seek(SeekFrom::Start(2)).await);
    t.note("read from there", rest(&mut file).await);
}

/// Cutting a file short leaves the cursor where it was, past the new end.
/// Nothing is read there, and a write there leaves a hole.
async fn set_len_shorter_leaves_the_cursor_past_the_end(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_both(&path).await;
    t.note("seek", file.seek(SeekFrom::Start(8)).await);
    t.note("set_len", file.set_len(4).await);
    t.note("the cursor", file.stream_position().await);
    t.note("read", rest(&mut file).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("the cursor after the write", file.stream_position().await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
    t.note("set_len to nothing", file.set_len(0).await);
    t.note("the cursor then", file.stream_position().await);
    t.note("the file then", fs::read(&path).await.map(Bytes));
}

/// Making a file longer fills it with zeros and leaves the cursor where it
/// was, so the zeros are there to read. They are zeros also where the file
/// held bytes before it was cut short.
async fn set_len_longer_fills_with_zeros(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_both(&path).await;
    t.note("read eight bytes", next::<8>(&mut file).await);
    t.note("set_len", file.set_len(14).await);
    t.note("the cursor", file.stream_position().await);
    t.note("read on", rest(&mut file).await);
    t.note("set_len shorter", file.set_len(4).await);
    t.note("set_len longer again", file.set_len(8).await);
    t.note("the cursor then", file.stream_position().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// `set_len` waits for the write before it: with no flush, it cuts what was
/// written. The cursor stays past the write.
async fn set_len_waits_for_the_write_before_it(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("write", file.write_all(b"hello, world").await);
    t.note("set_len", file.set_len(5).await);
    t.note("the cursor", file.stream_position().await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A file that is open to read takes no other length: that is an invalid
/// argument, not a bad descriptor. A length that no signed number holds is
/// refused before the system is asked. Neither moves the cursor.
async fn set_len_that_fails_changes_nothing(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("read four bytes", next::<4>(&mut file).await);
    t.note("shorter, open to read", file.set_len(2).await);
    t.note("longer, open to read", file.set_len(20).await);
    t.note("the cursor", file.stream_position().await);
    let mut file = open_both(&path).await;
    t.note("seek, open to write", file.seek(SeekFrom::Start(4)).await);
    t.note("past the greatest offset", file.set_len(1 << 63).await);
    t.note("as long as a number goes", file.set_len(u64::MAX).await);
    t.note("the cursor then", file.stream_position().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A clone is the same open file: a read or a seek through either moves the
/// cursor of both, and the clone goes on from there alone.
async fn a_clone_shares_the_cursor(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let mut clone = file.try_clone().await.unwrap();
    t.note("read four bytes", next::<4>(&mut file).await);
    t.note("the cursor of the clone", clone.stream_position().await);
    t.note("read two through the clone", next::<2>(&mut clone).await);
    t.note("the cursor of the file", file.stream_position().await);
    t.note("seek the clone", clone.seek(SeekFrom::Start(1)).await);
    t.note("read two from there", next::<2>(&mut file).await);
    drop(file);
    t.note("read on through the clone", rest(&mut clone).await);
}

/// A file opened a second time has a cursor of its own: neither handle moves
/// the other's, and each writes where its own is.
async fn a_second_open_has_a_cursor_of_its_own(t: &mut Transcript) {
    let path = digits(t).await;
    let mut first = open_both(&path).await;
    let mut second = open_both(&path).await;
    t.note("read four through the first", next::<4>(&mut first).await);
    t.note("the cursor of the second", second.stream_position().await);
    t.note("write through the first", first.write_all(b"AB").await);
    t.note("flush", first.flush().await);
    t.note("write through the second", second.write_all(b"ab").await);
    t.note("flush that", second.flush().await);
    t.note("the cursor of the first", first.stream_position().await);
    t.note("and of the second", second.stream_position().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A read that returns less than the buffer has room for moves the cursor by
/// what it returned: Tokio reads no further ahead than the caller takes, so
/// a seek from the cursor counts from the last byte read.
async fn a_seek_after_a_short_read(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    file.set_max_buf_size(4);
    let mut buf = [0; 8];
    let read = file.read(&mut buf).await;
    t.note("read, four bytes at most", read.map(|n| Bytes(&buf[..n])));
    t.note("seek by nothing", file.seek(SeekFrom::Current(0)).await);
    t.note("seek three on", file.seek(SeekFrom::Current(3)).await);
    let read = file.read(&mut buf).await;
    t.note("read the three bytes left", read.map(|n| Bytes(&buf[..n])));
    t.note("seek two back", file.seek(SeekFrom::Current(-2)).await);
    t.note("read on", rest(&mut file).await);
}

/// A read that is dropped before it is done has read nothing, as far as the
/// cursor goes. Tokio keeps what the thread read for the reads that follow,
/// and a seek counts from the last byte that one of them took.
async fn a_seek_after_a_read_that_was_dropped(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let held = Held::thread();
    let mut buf = [0; 8];
    let mut read = task::spawn(file.read(&mut buf));
    t.note("a read of eight bytes, polled once", read.poll());
    drop(read);
    held.release().await;
    t.note("read two bytes", next::<2>(&mut file).await);
    t.note("seek by nothing", file.seek(SeekFrom::Current(0)).await);
    t.note("read on", rest(&mut file).await);
}

/// A file keeps its cursor on the way to a `std` file and back, whichever
/// way it goes: `into_std`, `try_into_std`, `from_std` or `From`.
async fn a_file_keeps_its_cursor_as_a_std_file_and_back(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("read three bytes", next::<3>(&mut file).await);
    let mut std_file = file.into_std().await;
    t.note("the cursor after into_std", std_file.stream_position());
    let mut buf = [0; 2];
    let read = std_file.read_exact(&mut buf);
    t.note("read two bytes as a std file", read.map(|_| Bytes(buf)));
    let mut file = fs::File::from_std(std_file);
    t.note("the cursor after from_std", file.stream_position().await);
    t.note("read two bytes", next::<2>(&mut file).await);
    let converted = file.try_into_std();
    t.note("try_into_std succeeds", converted.is_ok());
    let mut std_file = converted.unwrap();
    t.note("the cursor after try_into_std", std_file.stream_position());
    t.note("seek as a std file", std_file.seek(SeekFrom::Current(1)));
    let mut file = fs::File::from(std_file);
    t.note("read on", rest(&mut file).await);
}

/// `into_std` waits for the write before it: the `std` file holds what was
/// written, and its cursor is past it.
async fn into_std_waits_for_the_write(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("write", file.write_all(b"hello").await);
    let mut std_file = file.into_std().await;
    t.note("the cursor of the std file", std_file.stream_position());
    let meta = std_file.metadata();
    t.note("the length of the file", meta.map(|meta| meta.len()));
    t.note("write as a std file", std_file.write_all(b", world"));
    let mut file = fs::File::from_std(std_file);
    t.note("the cursor back in Tokio", file.stream_position().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// While a write is in flight the file is not to be had: `try_into_std`
/// hands the file back, and takes it once the write is flushed.
async fn try_into_std_while_a_write_is_in_flight(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    let held = Held::thread();
    t.note("write", file.write_all(b"hello").await);
    let converted = file.try_into_std();
    t.note("try_into_std succeeds", converted.is_ok());
    held.release().await;
    // The file, whichever way it came back.
    let mut file = converted.map_or_else(|file| file, fs::File::from_std);
    t.note("flush", file.flush().await);
    t.note("try_into_std succeeds then", file.try_into_std().is_ok());
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// `start_seek` refuses while the file has an operation in flight, and
/// moves nothing. A write is in flight until something waits for it, and a
/// seek until `poll_complete` has.
async fn start_seek_while_an_operation_is_in_flight(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = open_both(&path).await;
    t.note("write", file.write_all(b"ab").await);
    let seek = Pin::new(&mut file).start_seek(SeekFrom::Start(5));
    t.note("start_seek after the write", seek);
    t.note("flush", file.flush().await);
    t.note("the cursor", file.stream_position().await);
    let seek = Pin::new(&mut file).start_seek(SeekFrom::Start(5));
    t.note("start_seek after the flush", seek);
    let seek = Pin::new(&mut file).start_seek(SeekFrom::Start(7));
    t.note("start_seek after that seek", seek);
    let seeked = poll_fn(|cx| Pin::new(&mut file).poll_complete(cx)).await;
    t.note("poll_complete", seeked);
    t.note("read two bytes", next::<2>(&mut file).await);
}

/// `start_seek` only starts a seek. One that the system refuses fails when
/// `poll_complete` completes it, and moves nothing.
async fn poll_complete_reports_a_failed_seek(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("seek to 3", file.seek(SeekFrom::Start(3)).await);
    let seek = Pin::new(&mut file).start_seek(SeekFrom::Current(-4));
    t.note("start_seek to before the start", seek);
    let seeked = poll_fn(|cx| Pin::new(&mut file).poll_complete(cx)).await;
    t.note("poll_complete", seeked);
    t.note("the cursor", file.stream_position().await);
}

/// With no seek to complete, `poll_complete` tells where the last seek
/// ended, not where the reads since have left the cursor. Tokio documents
/// the position as one to rely on right after `start_seek` only.
async fn poll_complete_with_no_seek_under_way(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("seek", file.seek(SeekFrom::Start(2)).await);
    t.note("read four bytes", next::<4>(&mut file).await);
    let position = poll_fn(|cx| Pin::new(&mut file).poll_complete(cx)).await;
    t.note("poll_complete", position);
    t.note("stream_position", file.stream_position().await);
}

cases!(
    a_seek_from_the_start,
    a_seek_from_the_cursor,
    a_seek_from_the_end,
    a_seek_that_fails_moves_nothing,
    a_write_past_the_end_leaves_a_hole,
    the_cursor_follows_reads_and_writes,
    a_seek_waits_for_the_write_before_it,
    a_read_or_a_write_that_fails_leaves_the_cursor,
    an_append_lands_at_the_end_wherever_the_cursor_is,
    an_append_lands_at_the_end_as_it_is_now,
    a_file_that_reads_and_appends,
    set_len_shorter_leaves_the_cursor_past_the_end,
    set_len_longer_fills_with_zeros,
    set_len_waits_for_the_write_before_it,
    set_len_that_fails_changes_nothing,
    a_clone_shares_the_cursor,
    a_second_open_has_a_cursor_of_its_own,
    a_seek_after_a_short_read,
    #[one_thread]
    a_seek_after_a_read_that_was_dropped,
    a_file_keeps_its_cursor_as_a_std_file_and_back,
    into_std_waits_for_the_write,
    #[one_thread]
    try_into_std_while_a_write_is_in_flight,
    start_seek_while_an_operation_is_in_flight,
    poll_complete_reports_a_failed_seek,
    poll_complete_with_no_seek_under_way,
);
