use super::*;
use std::io::{self, ErrorKind, SeekFrom};
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use tokio::io::{copy, AsyncBufReadExt, AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::io::{BufReader, BufWriter};
use tokio::task::{spawn_blocking, JoinError};

/// Bytes that tell where in a file they belong: the pattern is as long as
/// a prime, so no two buffers of a file start alike.
fn pattern(len: usize) -> Vec<u8> {
    (0..len).map(|i| (i % 251) as u8).collect()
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

/// Saves `contents` as the file at `path`: writes them under a temporary
/// name beside it, and renames that over it, so that the path never names
/// half a file.
async fn save(path: &Path, contents: &[u8]) -> io::Result<()> {
    let temporary = path.with_extension("tmp");
    let mut file = fs::File::create_new(&temporary).await?;
    file.write_all(contents).await?;
    file.sync_all().await?;
    fs::rename(&temporary, path).await?;
    // The new name is durable once its directory is synced.
    let dir = fs::File::open(path.parent().unwrap()).await?;
    dir.sync_all().await
}

/// A save by rename replaces the file whole: a reader that had the old
/// file open reads it to its end, though no name is left of it, and whoever
/// opens the path from then on finds the new one.
async fn a_save_by_rename_replaces_the_file_whole(t: &mut Transcript) {
    let path = t.path("settings");
    fs::write(&path, b"the old settings").await.unwrap();
    let old = fs::metadata(&path).await.unwrap();
    let mut reader = fs::File::open(&path).await.unwrap();
    t.note("a reader starts on the file", next::<7>(&mut reader).await);
    t.note("save", save(&path, b"the new settings").await);
    t.note("the reader reads on", rest(&mut reader).await);
    let names = reader.metadata().await.map(|meta| meta.nlink());
    t.note("the names of the file it reads", names);
    t.note("the file by its path", fs::read_to_string(&path).await);
    let new = fs::metadata(&path).await.unwrap();
    t.note("is another file than before", new.ino() != old.ino());
    t.note("what is left", tree(t.root()).await);
}

/// A save into a directory that is not there fails before it writes. A
/// save over a directory fails at the rename, and leaves its temporary file
/// behind, in the way of the next save until it is removed.
async fn a_save_that_fails_at_the_rename_leaves_its_temporary_file(t: &mut Transcript) {
    let (taken, nowhere) = (t.path("settings"), t.path("missing/settings"));
    fs::create_dir(&taken).await.unwrap();
    t.note("save where no directory is", save(&nowhere, b"new").await);
    t.note("save over a directory", save(&taken, b"new").await);
    t.note("what is left", tree(t.root()).await);
    t.note("save over it again", save(&taken, b"new").await);
    let removed = fs::remove_file(taken.with_extension("tmp")).await;
    t.note("remove the temporary file", removed);
    t.note("what is left then", tree(t.root()).await);
}

/// A file that nobody may write is refused a write in place, and is
/// replaced by a save all the same: a rename asks for a directory that may
/// be written, not for a file that may.
async fn a_save_by_rename_replaces_a_file_that_is_read_only(t: &mut Transcript) {
    let path = t.path("settings");
    fs::write(&path, b"the old settings").await.unwrap();
    let read_only = Permissions::from_mode(0o444);
    fs::set_permissions(&path, read_only).await.unwrap();
    let written = fs::write(&path, b"the new settings").await;
    t.note("write in place", written);
    t.note("the file", fs::read_to_string(&path).await);
    t.note("save", save(&path, b"the new settings").await);
    t.note("what is left", tree(t.root()).await);
}

/// Opens the log at `path` to append, and makes it if it is not there.
async fn open_log(path: &Path) -> io::Result<fs::File> {
    let mut options = fs::File::options();
    options.append(true).create(true).open(path).await
}

/// Appends `line` to `log`, and waits until the file has it.
async fn log_line(log: &mut fs::File, line: &str) -> io::Result<()> {
    log.write_all(format!("{line}\n").as_bytes()).await?;
    log.flush().await
}

/// The lines of the file at `path`.
async fn lines_of(path: &Path) -> io::Result<Vec<String>> {
    let mut lines = BufReader::new(fs::File::open(path).await?).lines();
    let mut read = Vec::new();
    while let Some(line) = lines.next_line().await? {
        read.push(line);
    }
    Ok(read)
}

/// A log that is opened to append goes on where it ended, each time it is
/// opened: nothing that was there is written over, and the lines read back
/// in the order they were written.
async fn a_log_goes_on_where_it_ended_each_time_it_is_opened(t: &mut Transcript) {
    let path = t.path("app.log");
    t.note("the lines of no log", lines_of(&path).await);
    for run in ["first", "second", "third"] {
        let mut log = open_log(&path).await.unwrap();
        let started = log_line(&mut log, &format!("the {run} run starts")).await;
        let ended = log_line(&mut log, &format!("the {run} run ends")).await;
        t.note("log two lines", started.and(ended));
        let len = fs::metadata(&path).await.map(|meta| meta.len());
        t.note("the length of the log", len);
    }
    t.note("the lines", lines_of(&path).await);
}

/// The end of a log is not final to a reader of lines: it is told that
/// there is no line, and reads on once more is appended. A line that is
/// appended in two parts is two lines to a reader that comes in between.
async fn a_reader_of_lines_reads_on_once_more_is_appended(t: &mut Transcript) {
    let path = t.path("app.log");
    let mut log = open_log(&path).await.unwrap();
    log_line(&mut log, "one").await.unwrap();
    let mut tail = BufReader::new(fs::File::open(&path).await.unwrap()).lines();
    t.note("the line that is there", tail.next_line().await);
    t.note("at the end", tail.next_line().await);
    t.note("at the end still", tail.next_line().await);
    log_line(&mut log, "two").await.unwrap();
    log_line(&mut log, "three").await.unwrap();
    t.note("once two lines are appended", tail.next_line().await);
    t.note("the second of them", tail.next_line().await);
    t.note("at the new end", tail.next_line().await);
    log.write_all(b"fo").await.unwrap();
    log.flush().await.unwrap();
    t.note("once half a line is appended", tail.next_line().await);
    log_line(&mut log, "ur").await.unwrap();
    t.note("once the other half is", tail.next_line().await);
}

/// A record as a write-ahead log holds it: its length, and its bytes.
fn frame(record: &[u8]) -> Vec<u8> {
    let len = record.len() as u32;
    [&len.to_be_bytes()[..], record].concat()
}

/// Appends `record` to the write-ahead log `wal`, and syncs its data before
/// the caller is told: a record that is acknowledged is to be in the log.
async fn log_record(wal: &mut fs::File, record: &[u8]) -> io::Result<()> {
    wal.write_all(&frame(record)).await?;
    wal.sync_data().await
}

/// Reads the records of the write-ahead log `wal` from its start, up to
/// where it ends or a record is cut short. Tells them, and where the last
/// whole one ends: a log that is longer than that is torn.
async fn replay(wal: &mut fs::File) -> io::Result<(Vec<Bytes<Vec<u8>>>, u64)> {
    wal.rewind().await?;
    let (mut records, mut whole) = (Vec::new(), 0);
    loop {
        let record = async {
            let len = wal.read_u32().await?;
            let mut record = vec![0; len as usize];
            wal.read_exact(&mut record).await?;
            io::Result::Ok(record)
        };
        match record.await {
            Ok(record) => {
                whole += 4 + record.len() as u64;
                records.push(Bytes(record));
            }
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok((records, whole)),
            Err(error) => return Err(error),
        }
    }
}

/// `sync_data` waits for the write before it, so a record is in the log by
/// the time it is acknowledged: whoever looks at the file then finds it, with
/// no flush.
async fn a_record_is_in_the_log_once_sync_data_returns(t: &mut Transcript) {
    let path = t.path("wal");
    let mut wal = open_log(&path).await.unwrap();
    for record in [b"set a=1", b"set b=2", b"set a=3"] {
        t.note("log a record", log_record(&mut wal, record).await);
        let len = fs::metadata(&path).await.map(|meta| meta.len());
        t.note("the length of the log once acknowledged", len);
    }
    let mut wal = fs::File::open(&path).await.unwrap();
    t.note("the records, and where they end", replay(&mut wal).await);
}

/// A log whose last record was cut short replays up to the last whole one.
/// Cut back to there with `set_len`, it takes the next record in the place
/// of the torn one, wherever the reading left the cursor.
async fn a_torn_log_is_cut_back_to_its_last_whole_record(t: &mut Transcript) {
    let path = t.path("wal");
    let whole = [frame(b"set a=1"), frame(b"set b=2")].concat();
    let torn = &frame(b"del a")[..6];
    fs::write(&path, [&whole[..], torn].concat()).await.unwrap();
    let mut options = fs::File::options();
    let mut wal = options.read(true).append(true).open(&path).await.unwrap();
    let replayed = replay(&mut wal).await;
    t.note("the records, and where they end", &replayed);
    let len = wal.metadata().await.map(|meta| meta.len());
    t.note("the length of the log", len);
    let (_, whole) = replayed.unwrap();
    t.note("cut the log back", wal.set_len(whole).await);
    t.note("log a record", log_record(&mut wal, b"set c=3").await);
    t.note("the records then", replay(&mut wal).await);
}

/// A write that fails is reported by neither the write nor the `sync_data`
/// after it: the log acknowledges a record that it does not hold, and its
/// next write tells, without the number of the error. Here the log is open
/// to read, so that no write can work.
async fn a_log_acknowledges_a_record_that_it_failed_to_write(t: &mut Transcript) {
    let path = t.path("wal");
    fs::write(&path, frame(b"set a=1")).await.unwrap();
    let mut wal = fs::File::open(&path).await.unwrap();
    t.note("log a record", log_record(&mut wal, b"set b=2").await);
    t.note("log another", log_record(&mut wal, b"del a").await);
    t.note("the records, and where they end", replay(&mut wal).await);
}

/// Plants a small tree at `root`: files of several modes, an empty
/// directory, one that only its owner may enter, and links to a file and
/// to a directory.
async fn plant(root: &Path) {
    for dir in ["bin", "data/empty", "private"] {
        fs::create_dir_all(root.join(dir)).await.unwrap();
    }
    let files = [
        ("readme", 0o644, b"read me first\n".to_vec()),
        ("bin/run", 0o755, b"#!/bin/sh\n".to_vec()),
        ("data/table", 0o644, pattern(3000)),
        ("private/key", 0o600, b"secret".to_vec()),
    ];
    for (name, mode, contents) in files {
        let path = root.join(name);
        fs::write(&path, contents).await.unwrap();
        let mode = Permissions::from_mode(mode);
        fs::set_permissions(&path, mode).await.unwrap();
    }
    let owner_only = Permissions::from_mode(0o700);
    let private = root.join("private");
    fs::set_permissions(private, owner_only).await.unwrap();
    for (target, link) in [("data/table", "latest"), ("data", "shortcut")] {
        fs::symlink(target, root.join(link)).await.unwrap();
    }
}

/// What a walk finds of an entry: its path below where the walk began, what
/// it is, and the number of its inode.
type Found = (String, String, u64);

/// Walks the tree at `root` the way a program does that follows no link: it
/// asks each entry of a directory what it is, and goes on into those that
/// are directories.
async fn walk(root: &Path) -> io::Result<Vec<Found>> {
    let mut found = Vec::new();
    let mut pending = vec![root.to_owned()];
    while let Some(dir) = pending.pop() {
        let mut entries = fs::read_dir(&dir).await?;
        while let Some(entry) = entries.next_entry().await? {
            let (path, kind) = (entry.path(), entry.file_type().await?);
            let what = if kind.is_dir() {
                pending.push(path.clone());
                "a directory".to_owned()
            } else if kind.is_symlink() {
                let target = fs::read_link(&path).await?;
                format!("a link to {}", target.display())
            } else {
                format!("a file of {} bytes", entry.metadata().await?.len())
            };
            let below = path.strip_prefix(root).unwrap();
            found.push((below.display().to_string(), what, entry.ino()));
        }
    }
    found.sort();
    Ok(found)
}

/// A walk finds every entry of a tree once, as what the directory has it
/// as: a link is a link, wherever it leads. The inode of an entry is that of
/// the file, so two names of one file are told by it.
async fn a_walk_finds_every_entry_of_a_tree(t: &mut Transcript) {
    let root = t.path("tree");
    plant(&root).await;
    let (readme, other_name) = (root.join("readme"), root.join("data/readme"));
    fs::hard_link(&readme, &other_name).await.unwrap();
    let found = walk(&root).await.unwrap();
    let entry = |(path, what, _): &Found| format!("{path}: {what}");
    let entries: Vec<_> = found.iter().map(entry).collect();
    t.note("the entries", entries);
    let inode = |name: &str| {
        let named = found.iter().find(|(path, ..)| path == name);
        named.map(|(.., inode)| *inode)
    };
    let (first, second) = (inode("readme"), inode("data/readme"));
    t.note("two names of one file have one inode", first == second);
    t.note("and another file has another", first != inode("bin/run"));
    let meta = fs::metadata(&readme).await.unwrap();
    t.note("as its metadata has it", first == Some(meta.ino()));
}

/// Copies the tree at `from` to `to`, where nothing is yet: a directory for
/// each directory, with its mode, a copy of each file and a link for each
/// link. Tells how many bytes the files held.
async fn copy_tree(from: &Path, to: &Path) -> io::Result<u64> {
    let mut copied = 0;
    let mut pending = vec![(from.to_owned(), to.to_owned())];
    while let Some((from, to)) = pending.pop() {
        fs::create_dir(&to).await?;
        let mode = fs::metadata(&from).await?.permissions();
        fs::set_permissions(&to, mode).await?;
        let mut entries = fs::read_dir(&from).await?;
        while let Some(entry) = entries.next_entry().await? {
            let (from, to) = (entry.path(), to.join(entry.file_name()));
            let kind = entry.file_type().await?;
            if kind.is_dir() {
                pending.push((from, to));
            } else if kind.is_symlink() {
                fs::symlink(fs::read_link(&from).await?, &to).await?;
            } else {
                copied += fs::copy(&from, &to).await?;
            }
        }
    }
    Ok(copied)
}

/// A tree copied entry by entry is the same tree in another place: `copy`
/// carries the mode of a file with its bytes, and a link is made again from
/// what `read_link` tells. A second copy finds the first in its way.
async fn a_tree_is_copied_entry_by_entry(t: &mut Transcript) {
    let (from, to) = (t.path("tree"), t.path("copy"));
    plant(&from).await;
    t.note("copy the tree", copy_tree(&from, &to).await);
    let (original, copied) = (tree(&from).await, tree(&to).await);
    t.note("the copy", &copied);
    t.note("is as the tree", copied == original);
    t.note("copy the tree again", copy_tree(&from, &to).await);
    t.note("remove the copy", fs::remove_dir_all(&to).await);
    t.note("what is left", names(t.root()).await);
}

/// The names below `dir`, found by `std::fs` on the thread that calls.
fn walk_on_this_thread(dir: &Path) -> io::Result<Vec<String>> {
    let mut found = Vec::new();
    for entry in std_fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.file_type()?.is_dir() {
            let below = walk_on_this_thread(&entry.path())?;
            found.extend(below.iter().map(|path| format!("{name}/{path}")));
        }
        found.push(name);
    }
    found.sort();
    Ok(found)
}

/// A walk is work for a thread that may block: handed to `spawn_blocking`,
/// it reads the directories with `std::fs`, and the task waits for it.
async fn a_walk_is_handed_to_a_thread_that_may_block(t: &mut Transcript) {
    let root = t.path("tree");
    plant(&root).await;
    let walked = spawn_blocking(move || walk_on_this_thread(&root)).await;
    let stopped = |error: JoinError| match error.is_panic() {
        true => "the thread panicked",
        false => "the walk was cancelled",
    };
    t.note("the walk", walked.map_err(stopped));
}

/// Rotates the log at `path`, keeping two old ones: each takes the name of
/// the one before it, and replaces what had that name. Tells what the two
/// renames came to, that of the older log first.
async fn rotate(path: &Path) -> [io::Result<()>; 2] {
    let (first, second) = (path.with_extension("log.1"), path.with_extension("log.2"));
    let older = fs::rename(&first, &second).await;
    let newer = fs::rename(path, &first).await;
    [older, newer]
}

/// Logs rotate by renaming each to the next number: the oldest is replaced
/// by the one before it, and there is no log by the first name until one is
/// made. A log that is not there yet cannot be renamed, which is no harm.
async fn logs_rotate_by_renaming_each_to_the_next_number(t: &mut Transcript) {
    let path = t.path("app.log");
    for day in ["monday", "tuesday", "wednesday", "thursday"] {
        let mut log = open_log(&path).await.unwrap();
        log_line(&mut log, day).await.unwrap();
        drop(log);
        t.note("rotate", rotate(&path).await);
        t.note("the logs", tree(t.root()).await);
    }
}

/// A writer that keeps its log open across a rotation follows the file to
/// its new name: what it writes is in the old log, and there is no new one
/// until the writer opens the path again.
async fn a_writer_follows_its_log_to_the_new_name_until_it_reopens(t: &mut Transcript) {
    let path = t.path("app.log");
    let mut log = open_log(&path).await.unwrap();
    log_line(&mut log, "before the rotation").await.unwrap();
    t.note("rotate", rotate(&path).await);
    let written = log_line(&mut log, "after the rotation").await;
    t.note("write through the log that was open", written);
    t.note("the logs", tree(t.root()).await);
    let mut log = open_log(&path).await.unwrap();
    let written = log_line(&mut log, "in the new log").await;
    t.note("write once the path is opened again", written);
    t.note("the logs then", tree(t.root()).await);
}

/// Rotates the log at `path` under a writer that keeps it open: copies it,
/// and cuts it to nothing. Tells how many bytes the copy took.
async fn copy_and_truncate(path: &Path) -> io::Result<u64> {
    let copied = fs::copy(path, path.with_extension("log.1")).await?;
    fs::write(path, b"").await?;
    Ok(copied)
}

/// A log that is copied and cut to nothing under its writer stays whole if
/// the writer appends: its next line starts the log. A writer that writes
/// at its cursor goes on where the log used to end, past a hole of zeros.
async fn a_log_cut_to_nothing_under_its_writer(t: &mut Transcript) {
    let (appended, written) = (t.path("appended.log"), t.path("written.log"));
    let mut appender = open_log(&appended).await.unwrap();
    let mut writer = fs::File::create(&written).await.unwrap();
    for log in [&mut appender, &mut writer] {
        log_line(log, "before the rotation").await.unwrap();
    }
    let rotated = copy_and_truncate(&appended).await;
    t.note("rotate the log of the writer that appends", rotated);
    let rotated = copy_and_truncate(&written).await;
    t.note("rotate the log of the one that does not", rotated);
    for log in [&mut appender, &mut writer] {
        log_line(log, "after").await.unwrap();
    }
    t.note("the logs", tree(t.root()).await);
}

/// An entry of a listing has its type from when the directory was listed,
/// and asks for nothing: a log that was rotated away since is still a file
/// to it. Its metadata is asked for anew, by the name, and tells of what has
/// the name by then.
async fn an_entry_keeps_the_type_it_was_listed_with_through_a_rotation(t: &mut Transcript) {
    let (path, old) = (t.path("app.log"), t.path("app.log.1"));
    fs::write(&path, b"tuesday\n").await.unwrap();
    fs::write(&old, b"monday\n").await.unwrap();
    let mut listing = fs::read_dir(t.root()).await.unwrap();
    let mut listed = Vec::new();
    while let Some(entry) = listing.next_entry().await.unwrap() {
        listed.push(entry);
    }
    listed.sort_by_key(|entry| entry.file_name());
    t.note("rotate", rotate(&path).await);
    for entry in listed {
        t.note("an entry of the listing", entry.file_name());
        let kind = entry.file_type().await;
        t.note("it is a file", kind.map(|kind| kind.is_file()));
        let meta = entry.metadata().await;
        t.note("its length", meta.map(|meta| meta.len()));
    }
}

/// `copy` carries a file whole, however many of its buffers that takes, and
/// tells how many bytes. It writes at the other file's cursor and flushes
/// it: files copied one after the other are joined, and there once the last
/// copy returns.
async fn copy_carries_files_into_one(t: &mut Transcript) {
    let (first, second, joined) = (t.path("first"), t.path("second"), t.path("joined"));
    let (head, body) = (b"a short header\n".to_vec(), pattern(300_000));
    fs::write(&first, &head).await.unwrap();
    fs::write(&second, &body).await.unwrap();
    let mut to = fs::File::create(&joined).await.unwrap();
    for from in [&first, &second] {
        let mut from = fs::File::open(from).await.unwrap();
        t.note("copy", copy(&mut from, &mut to).await);
        t.note("copy what is left of it", copy(&mut from, &mut to).await);
    }
    let held = fs::read(&joined).await.unwrap();
    t.note("the file they were copied into", Bytes(&held));
    let joined = [head, body].concat();
    t.note("is the two, one after the other", held == joined);
}

/// A copy into a file that is open to read fails with the error of the
/// write, number and all, and leaves the file as it was: the copy flushes
/// what it wrote, and the flush tells.
async fn a_copy_into_a_file_open_to_read_fails(t: &mut Transcript) {
    let (from, to) = (t.path("from"), t.path("to"));
    fs::write(&from, b"0123456789").await.unwrap();
    fs::write(&to, b"as it was").await.unwrap();
    let mut source = fs::File::open(&from).await.unwrap();
    let mut target = fs::File::open(&to).await.unwrap();
    t.note("copy", copy(&mut source, &mut target).await);
    t.note("the file to copy into", fs::read(&to).await.map(Bytes));
}

/// A buffered writer is rid of its bytes once it has handed them to the
/// file, whether or not the file can write them: the flush tells of the
/// failure, and the next one has nothing left to write. Here the file is
/// open to read, so that no write can work.
async fn a_flush_that_fails_leaves_a_buffered_writer_empty(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"as it was").await.unwrap();
    let mut writer = BufWriter::new(fs::File::open(&path).await.unwrap());
    t.note("write", writer.write_all(b"hello").await);
    t.note("flush", writer.flush().await);
    t.note("what the writer still holds", Bytes(writer.buffer()));
    t.note("flush again", writer.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// A buffered reader reads ahead: the file is further on than what the
/// reader handed out, and reading the file itself misses what the reader
/// held. A seek through the reader counts from what it handed out, and takes
/// the file there.
async fn a_buffered_reader_reads_ahead_of_what_it_hands_out(t: &mut Transcript) {
    let path = t.path("file");
    fs::write(&path, b"one\ntwo\nthree\nfour\n").await.unwrap();
    let file = fs::File::open(&path).await.unwrap();
    let mut reader = BufReader::with_capacity(8, file);
    let mut line = String::new();
    let read = reader.read_line(&mut line).await;
    t.note("read a line", read.map(|_| &line));
    t.note("what the reader holds beyond it", Bytes(reader.buffer()));
    let cursor = reader.get_mut().stream_position().await;
    t.note("the cursor of the file", cursor);
    let mut file = reader.into_inner();
    t.note("the rest, read from the file", rest(&mut file).await);
    t.note("rewind", file.rewind().await);
    let mut reader = BufReader::with_capacity(8, file);
    let read = reader.read_line(&mut line).await;
    t.note("read the line again", read);
    t.note("the cursor of the reader", reader.stream_position().await);
    let mut file = reader.into_inner();
    t.note("the rest, read from the file then", rest(&mut file).await);
}

/// A buffered writer seeks like the file it writes to, once it has written
/// out what it holds: so a header is filled in after the body that it
/// tells the length of.
async fn a_header_is_filled_in_after_the_body_it_describes(t: &mut Transcript) {
    let path = t.path("file");
    let mut writer = BufWriter::new(fs::File::create(&path).await.unwrap());
    t.note("leave room for the header", writer.write_all(&[0; 4]).await);
    for part in ["a body ", "in three ", "parts"] {
        writer.write_all(part.as_bytes()).await.unwrap();
    }
    let end = writer.stream_position().await;
    t.note("where the body ends", &end);
    t.note("seek to the header", writer.rewind().await);
    let len = end.unwrap() as u32 - 4;
    t.note("write the length of the body", writer.write_u32(len).await);
    t.note("seek to the end", writer.seek(SeekFrom::End(0)).await);
    t.note("flush", writer.flush().await);
    t.note("the file", fs::read(&path).await.map(Bytes));
}

/// The bytes of a record in a table of them.
const RECORD: u64 = 8;

/// Opens the table at `path` to read and to write, and makes it if it is
/// not there.
async fn open_table(path: &Path) -> fs::File {
    let mut options = fs::File::options();
    let options = options.read(true).write(true).create(true);
    options.open(path).await.unwrap()
}

/// Writes `record` where the table has its record number `index`.
async fn put(table: &mut fs::File, index: u64, record: &[u8]) -> io::Result<()> {
    table.seek(SeekFrom::Start(index * RECORD)).await?;
    table.write_all(record).await
}

/// Reads the record number `index` of the table.
async fn get(table: &mut fs::File, index: u64) -> io::Result<Bytes<[u8; 8]>> {
    table.seek(SeekFrom::Start(index * RECORD)).await?;
    next(table).await
}

/// How many records the table holds, going by where it ends.
async fn count(table: &mut fs::File) -> io::Result<u64> {
    let end = table.seek(SeekFrom::End(0)).await?;
    Ok(end / RECORD)
}

/// Records of one size are written and read at their offsets, in any
/// order, through one handle: each seek waits for the write before it. A
/// record is changed in place by stepping back over it once it is read,
/// and one past the last is not there to read.
async fn records_are_written_and_read_at_their_offsets(t: &mut Transcript) {
    let path = t.path("table");
    let mut table = open_table(&path).await;
    for index in [2, 0, 3, 1] {
        let record = format!("record {index}");
        let put = put(&mut table, index, record.as_bytes()).await;
        t.note("put a record", put);
    }
    t.note("how many the table holds", count(&mut table).await);
    for index in [3, 0, 2] {
        t.note("get a record", get(&mut table, index).await);
    }
    t.note("get the second", get(&mut table, 1).await);
    t.note("step back over it", table.seek(SeekFrom::Current(-8)).await);
    t.note("write it again", table.write_all(b"RECORD 1").await);
    t.note("read the one after it", next::<8>(&mut table).await);
    t.note("get one past the last", get(&mut table, 4).await);
    t.note("flush", table.flush().await);
    t.note("the table", fs::read(&path).await.map(Bytes));
}

/// Creates the file at `path` and writes `contents` to it, a part at a
/// time.
async fn write_in_parts(path: PathBuf, contents: &[u8]) -> io::Result<()> {
    let mut file = fs::File::create(path).await?;
    for part in contents.chunks(1 << 16) {
        file.write_all(part).await?;
    }
    file.flush().await
}

/// Files that are written at once, in one `join!`, are each written whole,
/// and one that cannot be made fails alone. They are read at once as well.
async fn several_files_are_written_at_once(t: &mut Transcript) {
    let (small, large) = (b"0123456789".to_vec(), pattern(1 << 20));
    let written = tokio::join!(
        write_in_parts(t.path("small"), &small),
        write_in_parts(t.path("missing/file"), &small),
        write_in_parts(t.path("large"), &large),
        write_in_parts(t.path("empty"), &[]),
    );
    t.note("small, in no directory, large, empty", written);
    let (first, second) = (t.path("small"), t.path("large"));
    let (first, second) = tokio::join!(fs::read(first), fs::read(second));
    let first = first.map(|held| held == small);
    let second = second.map(|held| held == large);
    t.note("small and large read back as written", (first, second));
    t.note("what is left", tree(t.root()).await);
}

/// The writers of a `join!` work side by side: Tokio hands each operation
/// on a file to a thread, and a task that waits for one lets the others run.
/// So a writer with a lot to write is not done before the other has begun.
async fn the_writers_of_a_join_work_side_by_side(t: &mut Transcript) {
    let (long, short) = (t.path("long"), t.path("short"));
    let lines = async {
        let mut file = fs::File::create(&long).await?;
        // More operations than Tokio lets a task make before it has to
        // give way, were each of them done by the time it is asked for.
        for _ in 0..1000 {
            file.write_all(b"one line of many\n").await?;
            file.flush().await?;
        }
        fs::try_exists(&short).await
    };
    let (begun, written) = tokio::join!(lines, fs::write(&short, b"one line\n"));
    t.note("the other had begun when the long one was done", begun);
    t.note("the other", written);
}

/// Appends `lines` lines to the log at `path`, through a handle of its own.
async fn append_lines(path: PathBuf, name: &str, lines: usize) -> io::Result<()> {
    let mut log = open_log(&path).await?;
    for line in 0..lines {
        log_line(&mut log, &format!("{name} {line:02}")).await?;
    }
    Ok(())
}

/// Tasks that append to one log at once, each through a handle of its own,
/// leave every line whole: an append is one write at the end as it is then.
/// How the lines of the tasks mix is up to the system, and each task finds
/// its own in the order it wrote them.
async fn tasks_append_to_one_log_at_once(t: &mut Transcript) {
    let path = t.path("app.log");
    let names = ["ant", "bee", "cat"];
    let tasks = names.map(|name| tokio::spawn(append_lines(path.clone(), name, 20)));
    for task in tasks {
        t.note("a task", task.await.unwrap());
    }
    let mut lines = lines_of(&path).await.unwrap();
    let in_order = |name: &&str| {
        let own = lines.iter().filter(|line| line.starts_with(name));
        own.is_sorted()
    };
    let ordered = names.iter().all(in_order);
    t.note("each task finds its lines in order", ordered);
    lines.sort();
    t.note("how many lines there are", lines.len());
    t.note("the lines, sorted", Bytes(lines.join("\n")));
}

/// Appends a record of `byte`s to the log at `path`, through a handle of
/// its own that takes eight bytes in one write.
async fn append_in_parts(path: PathBuf, byte: u8) -> io::Result<()> {
    let mut log = open_log(&path).await?;
    log.set_max_buf_size(8);
    // Two hundred parts: more than Tokio lets a task write before it has
    // to give way.
    log.write_all(&[byte; 1600]).await?;
    log.flush().await
}

/// A record that is more than the buffer of a file is appended in parts, a
/// write for each, and the parts of another task's record come in between:
/// the log does not hold each record in one piece. A file starts with a
/// buffer of two mebibytes, which is made small here.
async fn records_appended_in_parts_mix_with_those_of_another_task(t: &mut Transcript) {
    let path = t.path("app.log");
    let first = append_in_parts(path.clone(), b'a');
    let second = append_in_parts(path.clone(), b'b');
    t.note("append two records at once", tokio::join!(first, second));
    let held = fs::read(&path).await.unwrap();
    t.note("the length of the log", held.len());
    let pieces = held.chunk_by(|one, next| one == next).count();
    t.note("each record is there in one piece", pieces == 2);
}

cases!(
    a_save_by_rename_replaces_the_file_whole,
    a_save_that_fails_at_the_rename_leaves_its_temporary_file,
    a_save_by_rename_replaces_a_file_that_is_read_only,
    a_log_goes_on_where_it_ended_each_time_it_is_opened,
    a_reader_of_lines_reads_on_once_more_is_appended,
    a_record_is_in_the_log_once_sync_data_returns,
    a_torn_log_is_cut_back_to_its_last_whole_record,
    a_log_acknowledges_a_record_that_it_failed_to_write,
    a_walk_finds_every_entry_of_a_tree,
    a_tree_is_copied_entry_by_entry,
    a_walk_is_handed_to_a_thread_that_may_block,
    logs_rotate_by_renaming_each_to_the_next_number,
    a_writer_follows_its_log_to_the_new_name_until_it_reopens,
    a_log_cut_to_nothing_under_its_writer,
    an_entry_keeps_the_type_it_was_listed_with_through_a_rotation,
    copy_carries_files_into_one,
    a_copy_into_a_file_open_to_read_fails,
    a_flush_that_fails_leaves_a_buffered_writer_empty,
    a_buffered_reader_reads_ahead_of_what_it_hands_out,
    a_header_is_filled_in_after_the_body_it_describes,
    records_are_written_and_read_at_their_offsets,
    several_files_are_written_at_once,
    the_writers_of_a_join_work_side_by_side,
    tasks_append_to_one_log_at_once,
    records_appended_in_parts_mix_with_those_of_another_task,
);
