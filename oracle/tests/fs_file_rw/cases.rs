use super::*;
use std::io::{IoSlice, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWrite, AsyncWriteExt};

/// The buffer of a file is two of these, until `set_max_buf_size`.
const MIB: usize = 1 << 20;

/// A file that holds the ten digits.
async fn digits(t: &Transcript) -> PathBuf {
    let path = t.path("file");
    fs::write(&path, b"0123456789").await.unwrap();
    path
}

/// Bytes that tell where in a file they belong: the pattern is as long as
/// a prime, so no two buffers of a file start alike.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
}

/// What is written and flushed is what is read back, one write after the
/// other.
async fn a_write_is_read_back(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("write", file.write_all(b"hello").await);
    t.note("write more", file.write_all(b", world").await);
    t.note("flush", file.flush().await);
    t.note("read", fs::read(&path).await.map(Bytes));
    t.note("what is left", tree(t.root()).await);
}

/// A write returns once Tokio has the bytes, and a thread writes them to
/// the file after that. The flush waits for the thread, and the file holds
/// the bytes when it returns.
async fn a_write_returns_before_the_file_holds_it(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    let held = Held::thread();
    t.note("write", file.write_all(b"hello").await);
    let meanwhile = std_fs::read(&path);
    t.note("the file, with the thread busy", meanwhile.map(Bytes));
    t.note("flush, with the thread busy", soon(file.flush()).await);
    held.release().await;
    t.note("flush", file.flush().await);
    t.note("the file then", std_fs::read(&path).map(Bytes));
}

/// A handle reads back what it wrote without a flush: its reads wait for
/// its writes.
async fn a_handle_reads_back_what_it_wrote(t: &mut Transcript) {
    let mut file = fs::File::create_new(t.path("file")).await.unwrap();
    t.note("write", file.write_all(b"hello").await);
    t.note("read past it", file.read(&mut [0; 4]).await);
    t.note("rewind", file.rewind().await);
    let mut back = Vec::new();
    let read = file.read_to_end(&mut back).await;
    t.note("read", read.map(|_| Bytes(&back)));
}

/// Reads and writes move one cursor: a write lands where the read before
/// it stopped, over what was there, and the next read goes on behind it.
async fn a_write_lands_where_the_read_stopped(t: &mut Transcript) {
    let path = digits(t).await;
    let mut options = fs::File::options();
    let mut file = options.read(true).write(true).open(&path).await.unwrap();
    let mut buf = [0; 4];
    let read = file.read(&mut buf).await;
    t.note("read", read.map(|n| Bytes(&buf[..n])));
    t.note("write", file.write_all(b"XY").await);
    let read = file.read(&mut buf).await;
    t.note("read on", read.map(|n| Bytes(&buf[..n])));
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// Reading at the end reads nothing, however often, and so does reading
/// past it. Neither is an error, and neither makes the file longer.
async fn reads_at_and_past_the_end(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let mut buf = [0; 4];
    t.note("seek to the end", file.seek(SeekFrom::End(0)).await);
    t.note("read", file.read(&mut buf).await);
    t.note("read again", file.read(&mut buf).await);
    t.note("read_to_end", file.read_to_end(&mut Vec::new()).await);
    t.note("seek past the end", file.seek(SeekFrom::Start(20)).await);
    t.note("read there", file.read(&mut buf).await);
    t.note("read_to_end there", file.read_to_end(&mut Vec::new()).await);
    let meta = file.metadata().await;
    t.note("the length of the file", meta.map(|meta| meta.len()));
}

/// The end is not final: a read that found nothing finds what another
/// handle wrote and flushed since.
async fn a_read_at_the_end_finds_what_is_written_later(t: &mut Transcript) {
    let path = t.path("file");
    let mut writer = fs::File::create(&path).await.unwrap();
    let mut reader = fs::File::open(&path).await.unwrap();
    let mut buf = [0; 8];
    t.note("read an empty file", reader.read(&mut buf).await);
    writer.write_all(b"hello").await.unwrap();
    writer.flush().await.unwrap();
    let read = reader.read(&mut buf).await;
    t.note("read once it is written", read.map(|n| Bytes(&buf[..n])));
    t.note("read at the new end", reader.read(&mut buf).await);
}

/// A file cut short leaves a handle that had read further past its end. It
/// reads nothing there, and goes on once the file is that long again.
async fn a_read_past_the_end_of_a_file_cut_short(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let mut buf = [0; 8];
    t.note("read eight bytes", file.read_exact(&mut buf).await);
    fs::write(&path, b"ab").await.unwrap();
    t.note("read past the new end", file.read(&mut buf).await);
    fs::write(&path, b"abcdefghijkl").await.unwrap();
    let read = file.read(&mut buf).await;
    t.note("read once it is longer", read.map(|n| Bytes(&buf[..n])));
}

/// A buffer shorter than the file takes it a part at a time: each read
/// goes on where the last one stopped, and the last takes what is left.
async fn a_short_buffer_takes_the_file_in_parts(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let mut buf = [0; 4];
    for label in ["read", "read on", "read the rest", "read at the end"] {
        let read = file.read(&mut buf).await;
        t.note(label, read.map(|n| Bytes(&buf[..n])));
    }
}

/// `read_exact` fills its buffer. Where the file ends before the buffer
/// is full it fails, having read to the end.
async fn read_exact_fills_the_buffer_or_fails(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let mut buf = [0; 4];
    let read = file.read_exact(&mut buf).await;
    t.note("four bytes", read.map(|_| Bytes(buf)));
    t.note("eight of the six left", file.read_exact(&mut [0; 8]).await);
    t.note("what is left then", file.read_to_end(&mut Vec::new()).await);
}

/// `read_to_end` and `read_to_string` add what is left of the file to what
/// the buffer holds, and tell how many bytes that was.
async fn reading_to_the_end_adds_to_the_buffer(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, "0123456789 héllo").await.unwrap();
    let mut file = fs::File::open(&path).await.unwrap();
    file.read_exact(&mut [0; 4]).await.unwrap();
    let mut bytes = b"so far: ".to_vec();
    let read = file.read_to_end(&mut bytes).await;
    t.note("read_to_end", read.map(|n| (n, Bytes(&bytes))));
    t.note("read_to_end again", file.read_to_end(&mut bytes).await);
    let mut file = fs::File::open(&path).await.unwrap();
    let mut text = String::from("so far: ");
    let read = file.read_to_string(&mut text).await;
    t.note("read_to_string", read.map(|n| (n, &text)));
}

/// Text that is not UTF-8 is read to the end of the file and then
/// refused: the string is left as it was.
async fn read_to_string_refuses_what_is_not_utf8(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"caf\xe9 au lait").await.unwrap();
    let mut file = fs::File::open(&path).await.unwrap();
    let mut text = String::from("so far");
    t.note("read_to_string", file.read_to_string(&mut text).await);
    t.note("the string", &text);
    t.note("what is left", file.read_to_end(&mut Vec::new()).await);
    t.note("by its path", fs::read_to_string(&path).await);
}

/// A file larger than the buffer is written and read back whole, a buffer
/// at a time.
async fn a_file_larger_than_the_buffer(t: &mut Transcript) {
    let path = t.path("file");
    let data = pattern(5 * MIB);
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("write five mebibytes", file.write_all(&data).await);
    t.note("flush", file.flush().await);
    let mut file = fs::File::open(&path).await.unwrap();
    let mut back = Vec::new();
    t.note("read to the end", file.read_to_end(&mut back).await);
    t.note("what was read", Bytes(&back));
    t.note("is what was written", back == data);
}

/// One call moves no more than the buffer holds, which is two mebibytes
/// to start with: the rest is for the next call.
async fn one_call_moves_no_more_than_the_buffer(t: &mut Transcript) {
    let path = t.path("file");
    let data = pattern(3 * MIB);
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("the buffer", file.max_buf_size());
    t.note("a write of three mebibytes", file.write(&data).await);
    t.note("flush", file.flush().await);
    let meta = fs::metadata(&path).await;
    t.note("the length of the file", meta.map(|meta| meta.len()));
    fs::write(&path, &data).await.unwrap();
    let mut file = fs::File::open(&path).await.unwrap();
    let mut buf = vec![0; data.len()];
    t.note("a read into three mebibytes", file.read(&mut buf).await);
    t.note("the next read", file.read(&mut buf).await);
}

/// `set_max_buf_size` sets how much one call moves. `write_all` and
/// `read_to_end` move everything as before.
async fn set_max_buf_size_limits_one_call(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    file.set_max_buf_size(4);
    t.note("the buffer", file.max_buf_size());
    t.note("a write of ten bytes", file.write(b"0123456789").await);
    t.note("write the rest", file.write_all(b"456789").await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
    let mut file = fs::File::open(&path).await.unwrap();
    file.set_max_buf_size(4);
    let mut buf = [0; 10];
    let read = file.read(&mut buf).await;
    t.note("a read into ten bytes", read.map(|n| Bytes(&buf[..n])));
    let mut rest = Vec::new();
    let read = file.read_to_end(&mut rest).await;
    t.note("read to the end", read.map(|n| (n, Bytes(&rest))));
}

/// The buffer can be made larger as well: with four mebibytes of it, one
/// call moves three.
async fn a_larger_buffer_moves_more_in_one_call(t: &mut Transcript) {
    let data = pattern(3 * MIB);
    let mut file = fs::File::create_new(t.path("file")).await.unwrap();
    file.set_max_buf_size(4 * MIB);
    t.note("the buffer", file.max_buf_size());
    t.note("a write of three mebibytes", file.write(&data).await);
    t.note("rewind", file.rewind().await);
    let mut buf = vec![0; data.len()];
    t.note("a read into three mebibytes", file.read(&mut buf).await);
    t.note("is what was written", buf == data);
}

/// A clone starts with the buffer that its file has then. Each has its own
/// from there on.
async fn a_clone_starts_with_the_buffer_of_its_file(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    file.set_max_buf_size(4);
    let mut clone = file.try_clone().await.unwrap();
    file.set_max_buf_size(2);
    t.note("the buffer of the clone", clone.max_buf_size());
    t.note("the buffer of the file", file.max_buf_size());
    let mut buf = [0; 10];
    let read = clone.read(&mut buf).await;
    t.note("a read through the clone", read.map(|n| Bytes(&buf[..n])));
}

/// A buffer of no size is refused with a panic, and the file keeps the
/// buffer it had.
async fn a_buffer_of_no_size_is_refused(t: &mut Transcript) {
    let mut file = fs::File::create(t.path("file")).await.unwrap();
    let set = catch_unwind(AssertUnwindSafe(|| file.set_max_buf_size(0)));
    t.note("set_max_buf_size(0) panics", set.is_err());
    t.note("the buffer", file.max_buf_size());
    t.note("write", file.write_all(b"hello").await);
    t.note("flush", file.flush().await);
}

/// A file that is open to read takes no write. Tokio hands the write to a
/// thread, so the write itself succeeds and it is the flush that tells, once.
async fn a_write_to_a_file_open_to_read(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("write", file.write(b"ab").await);
    t.note("flush", file.flush().await);
    t.note("flush again", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// Without a flush it is the next write that tells of a write that
/// failed, and it takes nothing itself.
async fn the_next_write_reports_a_failed_write(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("write", file.write(b"ab").await);
    t.note("the next write", file.write(b"cd").await);
    t.note("the one after", file.write(b"ef").await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A `write_all` that takes more than one write fails itself: its second
/// write tells of its first.
async fn a_write_all_in_parts_to_a_file_open_to_read(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    file.set_max_buf_size(4);
    t.note("write_all", file.write_all(b"abcdefghij").await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// `shutdown` flushes, and so it tells of a write that failed.
async fn shutdown_reports_a_failed_write(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("write", file.write_all(b"ab").await);
    t.note("shutdown", file.shutdown().await);
    t.note("shutdown again", file.shutdown().await);
}

/// Only a flush or a write tells of a write that failed. What the handle does
/// in between succeeds, and leaves the flush the error's kind, not its number.
async fn a_failed_write_waits_for_the_flush(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    let mut buf = [0; 4];
    t.note("write", file.write(b"ab").await);
    let read = file.read(&mut buf).await;
    t.note("read", read.map(|n| Bytes(&buf[..n])));
    t.note("sync_all", file.sync_all().await);
    t.note("sync_data", file.sync_data().await);
    t.note("flush", file.flush().await);
    t.note("flush again", file.flush().await);
}

/// A file that is open to write does not give a read, and every way of
/// reading says so at once. The cursor stays where it was.
async fn a_read_from_a_file_open_to_write(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::options().write(true).open(&path).await.unwrap();
    t.note("read", file.read(&mut [0; 4]).await);
    t.note("read_exact", file.read_exact(&mut [0; 4]).await);
    t.note("read_to_end", file.read_to_end(&mut Vec::new()).await);
    let mut text = String::new();
    t.note("read_to_string", file.read_to_string(&mut text).await);
    t.note("write", file.write_all(b"ab").await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A read into no buffer reads nothing, and is no end of file. Tokio does not
/// ask the system for it, so a file open to write and a directory do the same.
async fn a_read_into_no_buffer(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("read into nothing", file.read(&mut []).await);
    let mut buf = [0; 4];
    let read = file.read(&mut buf).await;
    t.note("read", read.map(|n| Bytes(&buf[..n])));
    let mut file = fs::File::options().write(true).open(&path).await.unwrap();
    t.note("through a file open to write", file.read(&mut []).await);
    let mut dir = fs::File::open(t.root()).await.unwrap();
    t.note("through a directory", dir.read(&mut []).await);
}

/// A write of no bytes writes nothing. Tokio does not ask the system for
/// it, so a file that is open to read takes it.
async fn a_write_of_no_bytes(t: &mut Transcript) {
    let path = digits(t).await;
    let mut file = fs::File::options().write(true).open(&path).await.unwrap();
    t.note("write nothing", file.write(b"").await);
    t.note("write_all of nothing", file.write_all(b"").await);
    t.note("flush", file.flush().await);
    let mut file = fs::File::open(&path).await.unwrap();
    t.note("through a file open to read", file.write(b"").await);
    t.note("flush that", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// `shutdown` flushes what was written and closes nothing: the file takes
/// writes as before.
async fn shutdown_flushes_and_leaves_the_file_open(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("write", file.write_all(b"hello").await);
    t.note("shutdown", file.shutdown().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
    t.note("write more", file.write_all(b", world").await);
    t.note("flush", file.flush().await);
    t.note("the file then", fs::read(&path).await.map(Bytes));
}

/// `sync_all` and `sync_data` wait for what was written, as a flush does:
/// the file holds it when they return.
async fn sync_all_and_sync_data_wait_for_the_write(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("write", file.write_all(b"hello").await);
    t.note("sync_all", file.sync_all().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
    t.note("write more", file.write_all(b", world").await);
    t.note("sync_data", file.sync_data().await);
    t.note("the file then", fs::read(&path).await.map(Bytes));
}

/// A vectored write takes every slice it is given, as far as the buffer
/// goes.
async fn a_vectored_write_takes_every_slice(t: &mut Transcript) {
    let path = t.path("file");
    let mut file = fs::File::create(&path).await.unwrap();
    t.note("is_write_vectored", file.is_write_vectored());
    let slices = [IoSlice::new(b"ab"), IoSlice::new(b"cde")];
    t.note("write_vectored", file.write_vectored(&slices).await);
    file.set_max_buf_size(4);
    t.note("with a buffer of four", file.write_vectored(&slices).await);
    t.note("flush", file.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

cases!(
    a_write_is_read_back,
    #[one_thread]
    a_write_returns_before_the_file_holds_it,
    a_handle_reads_back_what_it_wrote,
    a_write_lands_where_the_read_stopped,
    reads_at_and_past_the_end,
    a_read_at_the_end_finds_what_is_written_later,
    a_read_past_the_end_of_a_file_cut_short,
    a_short_buffer_takes_the_file_in_parts,
    read_exact_fills_the_buffer_or_fails,
    reading_to_the_end_adds_to_the_buffer,
    read_to_string_refuses_what_is_not_utf8,
    a_file_larger_than_the_buffer,
    one_call_moves_no_more_than_the_buffer,
    set_max_buf_size_limits_one_call,
    a_larger_buffer_moves_more_in_one_call,
    a_clone_starts_with_the_buffer_of_its_file,
    a_buffer_of_no_size_is_refused,
    a_write_to_a_file_open_to_read,
    the_next_write_reports_a_failed_write,
    a_write_all_in_parts_to_a_file_open_to_read,
    shutdown_reports_a_failed_write,
    a_failed_write_waits_for_the_flush,
    a_read_from_a_file_open_to_write,
    a_read_into_no_buffer,
    a_write_of_no_bytes,
    shutdown_flushes_and_leaves_the_file_open,
    sync_all_and_sync_data_wait_for_the_write,
    a_vectored_write_takes_every_slice,
);
