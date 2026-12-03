use super::*;
use std::ffi::{OsStr, OsString};
use std::io;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The most bytes that a name may have, and that a path may.
const LONGEST_NAME: usize = 255;
const LONGEST_PATH: usize = 4095;

/// What a path leads to.
fn kind(meta: Metadata) -> &'static str {
    match (meta.is_dir(), meta.is_symlink()) {
        (true, _) => "a directory",
        (_, true) => "a link",
        _ => "a file",
    }
}

/// A name of `len` bytes.
fn name(len: usize) -> String {
    "x".repeat(len)
}

/// The path to `below` in the scratch directory that is `len` bytes long: by
/// way of dots, which lead nowhere else, and of one slash more where another
/// dot would be a byte too many.
fn padded(t: &Transcript, below: &str, len: usize) -> PathBuf {
    let room = len - t.path(below).as_os_str().len();
    let mut path = t.root().as_os_str().to_owned();
    path.push("/.".repeat(room / 2) + &"/"[..room % 2] + "/" + below);
    path.into()
}

/// The paths that a listing of `dir` gives its entries, in order.
async fn paths(dir: impl AsRef<Path>) -> io::Result<Vec<PathBuf>> {
    let mut entries = fs::read_dir(dir).await?;
    let mut paths = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        paths.push(entry.path());
    }
    paths.sort();
    Ok(paths)
}

/// The names in `dir` as the bytes they are, in order.
async fn raw_names(dir: impl AsRef<Path>) -> io::Result<Vec<Bytes<Vec<u8>>>> {
    let mut entries = fs::read_dir(dir).await?;
    let mut names = Vec::new();
    while let Some(entry) = entries.next_entry().await? {
        names.push(entry.file_name().into_vec());
    }
    names.sort();
    Ok(names.into_iter().map(Bytes).collect())
}

/// What every call that takes a path makes of `path`, which is to be one
/// that changes nothing. A call that takes two paths gets a file for the
/// other, or a name that is free.
async fn every(t: &mut Transcript, path: &Path) {
    let (other, free) = (t.path("other"), t.path("free"));
    fs::write(&other, b"other").await.unwrap();
    t.note("metadata", fs::metadata(path).await.map(kind));
    let meta = fs::symlink_metadata(path).await;
    t.note("symlink_metadata", meta.map(kind));
    t.note("try_exists", fs::try_exists(path).await);
    t.note("canonicalize", fs::canonicalize(path).await);
    t.note("read_link", fs::read_link(path).await);
    t.note("read", fs::read(path).await.map(Bytes));
    t.note("read_to_string", fs::read_to_string(path).await);
    t.note("read_dir", names(path).await);
    t.note("open", fs::File::open(path).await.map(drop));
    let opened = fs::File::options().write(true).open(path).await;
    t.note("open to write", opened.map(drop));
    t.note("create", fs::File::create(path).await.map(drop));
    t.note("create_new", fs::File::create_new(path).await.map(drop));
    t.note("write", fs::write(path, b"new").await);
    t.note("create_dir", fs::create_dir(path).await);
    t.note("create_dir_all", fs::create_dir_all(path).await);
    t.note("remove_file", fs::remove_file(path).await);
    t.note("remove_dir", fs::remove_dir(path).await);
    t.note("remove_dir_all", fs::remove_dir_all(path).await);
    t.note("rename from it", fs::rename(path, &free).await);
    t.note("rename to it", fs::rename(&other, path).await);
    t.note("hard_link from it", fs::hard_link(path, &free).await);
    t.note("hard_link to it", fs::hard_link(&other, path).await);
    t.note("symlink at it", fs::symlink(&other, path).await);
    t.note("copy from it", fs::copy(path, &free).await);
    t.note("copy to it", fs::copy(&other, path).await);
    let mode = Permissions::from_mode(0o600);
    t.note("set_permissions", fs::set_permissions(path, mode).await);
    t.note("what is left", tree(t.root()).await);
}

/// The empty path names nothing. Every call says so but `create_dir_all`,
/// which has nothing to make, and `try_exists`, which takes that for an answer.
async fn the_empty_path_names_nothing(t: &mut Transcript) {
    every(t, Path::new("")).await;
    t.note("a link to it", fs::symlink("", t.path("link")).await);
}

/// A path with a NUL byte in it is refused before the system is asked, by
/// every call alike and whatever else is wrong with the path.
async fn a_nul_byte_is_refused_by_every_call(t: &mut Transcript) {
    let path = t.path("nu\0l");
    every(t, &path).await;
    t.note("a link to it", fs::symlink("nu\0l", t.path("link")).await);
    let below = fs::metadata(t.path("other/nu\0l")).await;
    t.note("below a file", below.map(kind));
    let long = fs::metadata(padded(t, "\0", 5000)).await;
    t.note("at the end of a path too long", long.map(kind));
}

/// A path of more than 4095 bytes is refused whatever it names: here, the
/// scratch directory by a long way round. Only `canonicalize` takes it, and
/// that with glibc alone: the next case is about it.
async fn a_path_too_long_is_refused_whatever_it_names(t: &mut Transcript) {
    let long = padded(t, "", 5000);
    every(t, &long).await;
    t.note("a link to it", fs::symlink(&long, t.path("link")).await);
}

/// The `realpath` of glibc follows a path itself, a name at a time, so
/// `canonicalize` takes one too long for the system, and goes by what is on
/// its way. No C library has to: `realpath(3)` documents ENAMETOOLONG for
/// such a path, and the `realpath` of musl returns it.
async fn canonicalize_takes_a_path_of_any_length(t: &mut Transcript) {
    let root = t.root().to_owned();
    fs::create_dir(root.join("dir")).await.unwrap();
    fs::write(root.join("dir/file"), b"hello").await.unwrap();
    let dots = "./".repeat(2500);
    let ways = [
        ("canonicalize by dots", dots.clone() + "dir/file"),
        ("by slashes", "dir".to_owned() + &"/".repeat(5000) + "file"),
        ("by there and back", "dir/../".repeat(1000) + "dir/file"),
        ("a way to nothing", dots.clone() + "missing"),
        ("a way through a file", dots + "dir/file/below"),
    ];
    let refused = fs::metadata(root.join(&ways[0].1)).await;
    t.note("metadata by dots", refused.map(kind));
    for (label, way) in ways {
        t.note(label, fs::canonicalize(root.join(way)).await);
    }
}

/// A path may be 4095 bytes long, and not one more.
async fn a_path_of_4095_bytes_is_the_longest(t: &mut Transcript) {
    fs::create_dir(t.path("dir")).await.unwrap();
    let file = padded(t, "dir/file", LONGEST_PATH);
    t.note("write", fs::write(&file, b"hello").await);
    t.note("read", fs::read(&file).await.map(Bytes));
    t.note("canonicalize", fs::canonicalize(&file).await);
    let file = padded(t, "dir/file", LONGEST_PATH + 1);
    t.note("write by a byte more", fs::write(&file, b"again").await);
    t.note("read by a byte more", fs::read(&file).await.map(Bytes));
    let made = fs::create_dir(padded(t, "dir/sub", LONGEST_PATH)).await;
    t.note("create_dir", made);
    let made = fs::create_dir(padded(t, "dir/more", LONGEST_PATH + 1)).await;
    t.note("create_dir by a byte more", made);
    t.note("what is left", tree(t.root()).await);
}

/// The entries of a directory listed by the longest path have paths too long
/// to use, and tell what they are even so: `std` on glibc asks the directory
/// that the listing holds open, and Tokio keeps the type the listing gave.
async fn an_entry_answers_though_its_path_is_too_long(t: &mut Transcript) {
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), b"hello").await.unwrap();
    let mut entries = fs::read_dir(padded(t, "dir", LONGEST_PATH)).await.unwrap();
    let entry = entries.next_entry().await.unwrap().unwrap();
    let path = entry.path();
    t.note("the name", entry.file_name());
    let too_long = path.as_os_str().len() > LONGEST_PATH;
    t.note("the path is too long", too_long);
    t.note("metadata by the path", fs::metadata(&path).await.map(kind));
    t.note("metadata of the entry", entry.metadata().await.map(kind));
    let is_file = entry.file_type().await.map(|kind| kind.is_file());
    t.note("file_type of the entry says a file", is_file);
}

/// A name may be 255 bytes long, whatever it is the name of.
async fn a_name_of_255_bytes_is_the_longest(t: &mut Transcript) {
    let root = t.root().to_owned();
    let named = |first: &str| root.join(first.to_owned() + &name(LONGEST_NAME - 1));
    t.note("write", fs::write(named("f"), b"hello").await);
    t.note("read", fs::read(named("f")).await.map(Bytes));
    t.note("create_dir", fs::create_dir(named("d")).await);
    let inside = named("d").join(name(LONGEST_NAME));
    t.note("write below it", fs::write(&inside, b"inside").await);
    t.note("symlink", fs::symlink(&inside, named("l")).await);
    t.note("read by the link", fs::read(named("l")).await.map(Bytes));
    t.note("hard_link", fs::hard_link(named("f"), named("h")).await);
    t.note("rename", fs::rename(named("h"), named("r")).await);
    t.note("copy", fs::copy(named("r"), named("c")).await);
    t.note("remove_file", fs::remove_file(named("f")).await);
    let sized = |name: &String| (name.as_bytes()[0] as char, name.len());
    let sizes = |names: Vec<String>| names.iter().map(sized).collect::<Vec<_>>();
    let found = names(&root).await.map(sizes);
    t.note("the first byte and the length of each name", found);
}

/// A name of 256 bytes is too long, for every call alike. A link may point at
/// one even so, since nothing looks at its target until it is followed.
async fn a_name_of_256_bytes_is_too_long(t: &mut Transcript) {
    let long = name(LONGEST_NAME + 1);
    let (path, link) = (t.path(&long), t.path("link"));
    every(t, &path).await;
    t.note("a link to it", fs::symlink(&long, &link).await);
    let target = fs::read_link(&link).await;
    let len = target.map(|target| target.as_os_str().len());
    t.note("the length of its target", len);
    t.note("metadata by the link", fs::metadata(&link).await.map(kind));
}

/// The length of a name is counted in bytes, not in characters.
async fn the_length_of_a_name_is_counted_in_bytes(t: &mut Transcript) {
    let root = t.root().to_owned();
    let written = |name: String| fs::write(root.join(name), b"");
    t.note("85 signs of three bytes", written("€".repeat(85)).await);
    t.note("86 of them", written("€".repeat(86)).await);
    let mixed = written("é".repeat(127) + "x").await;
    t.note("127 letters of two bytes and one of one", mixed);
    t.note("128 letters of two bytes", written("é".repeat(128)).await);
    let counted = |name: &String| (name.chars().count(), name.len());
    let counts = |names: Vec<String>| names.iter().map(counted).collect::<Vec<_>>();
    let found = names(&root).await.map(counts);
    t.note("the characters and the bytes of each name", found);
}

/// A name too long fails where the path gets to it, and not before: a file or
/// a missing directory on the way fails first, and what was made by then stays.
async fn a_name_too_long_fails_where_the_path_gets_to_it(t: &mut Transcript) {
    let (root, long) = (t.root().to_owned(), name(LONGEST_NAME + 1));
    fs::create_dir(root.join("dir")).await.unwrap();
    fs::write(root.join("file"), b"hello").await.unwrap();
    let ways = [
        ("below a directory", "dir/<long>"),
        ("on the way to a file", "<long>/file"),
        ("on the way there and back", "<long>/../file"),
        ("below a file", "file/<long>"),
        ("below nothing", "missing/<long>"),
    ];
    for (label, way) in ways {
        let found = fs::metadata(root.join(way.replace("<long>", &long))).await;
        t.note(label, found.map(kind));
    }
    let made = fs::create_dir_all(root.join(format!("a/b/{long}/c"))).await;
    t.note("create_dir_all through it", made);
    t.note("what is left", tree(&root).await);
}

/// A file is no directory to go through: a path that goes on after one
/// fails for every call alike, and so do a dot and two dots after it.
async fn a_path_through_a_file_leads_nowhere(t: &mut Transcript) {
    fs::write(t.path("file"), b"hello").await.unwrap();
    let path = t.path("file/below");
    every(t, &path).await;
    let dot = fs::metadata(t.path("file/.")).await;
    t.note("a dot after the file", dot.map(kind));
    let back = fs::read(t.path("file/../file")).await;
    t.note("there and back", back.map(Bytes));
}

/// A slash after the name of a file asks for a directory and finds none. To
/// make a file there fails as on a directory, and to take the name as taken.
async fn a_trailing_slash_after_a_file(t: &mut Transcript) {
    fs::write(t.path("file"), b"hello").await.unwrap();
    let path = t.path("file/");
    every(t, &path).await;
}

/// A slash after the name of a directory changes nothing: it is a
/// directory that the path leads to. Its entries get no second slash.
async fn a_trailing_slash_after_a_directory(t: &mut Transcript) {
    let root = t.root().to_owned();
    let at = |below: &str| root.join(below);
    fs::create_dir(at("dir")).await.unwrap();
    fs::write(at("dir/file"), b"hello").await.unwrap();
    t.note("metadata", fs::metadata(at("dir/")).await.map(kind));
    t.note("canonicalize", fs::canonicalize(at("dir/")).await);
    t.note("the paths of its entries", paths(at("dir/")).await);
    t.note("open", fs::File::open(at("dir/")).await.map(drop));
    t.note("create", fs::File::create(at("dir/")).await.map(drop));
    t.note("read", fs::read(at("dir/")).await.map(Bytes));
    t.note("remove_file", fs::remove_file(at("dir/")).await);
    t.note("rename", fs::rename(at("dir/"), at("moved/")).await);
    t.note("hard_link", fs::hard_link(at("moved/"), at("twin")).await);
    t.note("remove_dir", fs::remove_dir(at("moved/")).await);
    t.note("remove_dir_all", fs::remove_dir_all(at("moved/")).await);
    t.note("what is left", tree(&root).await);
}

/// A free name with a slash after it can only become a directory. A file or
/// a copy, a link, and a file renamed to it are each refused in a way of
/// their own.
async fn a_trailing_slash_after_a_name_that_is_free(t: &mut Transcript) {
    let root = t.root().to_owned();
    let (file, new) = (root.join("file"), root.join("new/"));
    fs::write(&file, b"hello").await.unwrap();
    fs::create_dir(root.join("dir")).await.unwrap();
    t.note("metadata", fs::metadata(&new).await.map(kind));
    t.note("try_exists", fs::try_exists(&new).await);
    t.note("open", fs::File::open(&new).await.map(drop));
    t.note("create", fs::File::create(&new).await.map(drop));
    t.note("create_new", fs::File::create_new(&new).await.map(drop));
    t.note("write", fs::write(&new, b"new").await);
    t.note("copy to it", fs::copy(&file, &new).await);
    t.note("symlink at it", fs::symlink(&file, &new).await);
    t.note("hard_link to it", fs::hard_link(&file, &new).await);
    t.note("rename a file to it", fs::rename(&file, &new).await);
    let renamed = fs::rename(root.join("dir"), &new).await;
    t.note("rename a directory to it", renamed);
    t.note("create_dir", fs::create_dir(root.join("made/")).await);
    let made = fs::create_dir_all(root.join("a/b/")).await;
    t.note("create_dir_all", made);
    t.note("what is left", tree(&root).await);
}

/// A dot is the directory it is in, and no name of it: nothing is made, removed
/// or renamed by it, though `remove_dir_all` empties the directory first.
async fn a_dot_is_the_directory_it_is_in(t: &mut Transcript) {
    let root = t.root().to_owned();
    let (dot, file) = (root.join("dir/."), root.join("dir/file"));
    fs::create_dir(root.join("dir")).await.unwrap();
    fs::write(&file, b"hello").await.unwrap();
    t.note("metadata", fs::metadata(&dot).await.map(kind));
    t.note("canonicalize", fs::canonicalize(&dot).await);
    t.note("the paths of its entries", paths(&dot).await);
    let read = fs::read(root.join("dir/./././file")).await;
    t.note("read through dots", read.map(Bytes));
    t.note("open", fs::File::open(&dot).await.map(drop));
    t.note("create", fs::File::create(&dot).await.map(drop));
    t.note("create_new", fs::File::create_new(&dot).await.map(drop));
    t.note("create_dir", fs::create_dir(&dot).await);
    t.note("create_dir_all", fs::create_dir_all(&dot).await);
    t.note("symlink at it", fs::symlink("file", &dot).await);
    t.note("hard_link to it", fs::hard_link(&file, &dot).await);
    t.note("remove_file", fs::remove_file(&dot).await);
    t.note("remove_dir", fs::remove_dir(&dot).await);
    t.note("rename from it", fs::rename(&dot, root.join("moved")).await);
    t.note("rename to it", fs::rename(&file, &dot).await);
    let missing = fs::metadata(root.join("missing/.")).await;
    t.note("a dot below nothing", missing.map(kind));
    t.note("create_dir there", fs::create_dir(root.join("new/.")).await);
    t.note("remove_dir_all", fs::remove_dir_all(&dot).await);
    t.note("what is left", tree(&root).await);
}

/// Two dots are the directory above, and no name of it either. `remove_dir_all`
/// empties it, finds nothing by that path any more, and takes that for done.
async fn two_dots_are_the_directory_above(t: &mut Transcript) {
    let root = t.root().to_owned();
    let (up, file) = (root.join("dir/sub/.."), root.join("dir/file"));
    fs::create_dir_all(root.join("dir/sub")).await.unwrap();
    fs::write(&file, b"hello").await.unwrap();
    t.note("metadata", fs::metadata(&up).await.map(kind));
    t.note("canonicalize", fs::canonicalize(&up).await);
    t.note("the paths of its entries", paths(&up).await);
    let read = fs::read(root.join("dir/sub/../file")).await;
    t.note("read through them", read.map(Bytes));
    let written = fs::write(root.join("dir/sub/../new"), b"new").await;
    t.note("write through them", written);
    t.note("create", fs::File::create(&up).await.map(drop));
    t.note("create_dir", fs::create_dir(&up).await);
    t.note("create_dir_all", fs::create_dir_all(&up).await);
    t.note("remove_file", fs::remove_file(&up).await);
    t.note("remove_dir", fs::remove_dir(&up).await);
    let renamed = fs::rename(&up, root.join("moved")).await;
    t.note("rename from them", renamed);
    t.note("rename to them", fs::rename(&file, &up).await);
    t.note("what is there", tree(&root).await);
    t.note("remove_dir_all", fs::remove_dir_all(&up).await);
    t.note("what is left", tree(&root).await);
}

/// Two dots go up in the tree, not in the text: what is before them has to be
/// there, after a link they go up from its target, and at the top they stay.
async fn two_dots_go_by_the_tree_not_by_the_text(t: &mut Transcript) {
    let root = t.root().to_owned();
    fs::create_dir_all(root.join("a/b")).await.unwrap();
    fs::write(root.join("file"), b"at the top").await.unwrap();
    fs::write(root.join("a/file"), b"in a").await.unwrap();
    fs::symlink("a/b", root.join("link")).await.unwrap();
    let ways = [
        ("after nothing", "missing/../file"),
        ("after a file", "file/../file"),
        ("after directories", "a/b/../../file"),
        ("after a link", "link/../file"),
    ];
    for (label, way) in ways {
        t.note(label, fs::read(root.join(way)).await.map(Bytes));
    }
    let above = fs::canonicalize(root.join("link/..")).await;
    t.note("canonicalize them after a link", above);
    let top = root.join("../".repeat(64));
    t.note("far above the top", fs::canonicalize(&top).await);
    let back = top.join(root.strip_prefix("/").unwrap());
    t.note("and back down", fs::canonicalize(back).await);
}

/// Slashes that follow each other count as one, at the start of a path, in it
/// and at its end. The entries of a listing keep those it was asked by.
async fn repeated_slashes_count_as_one(t: &mut Transcript) {
    let root = t.root().to_owned();
    let slashed = |below: &str| {
        let mut path = OsString::from("/");
        path.push(&root);
        path.push("//".to_owned() + &below.replace('/', "///"));
        PathBuf::from(path)
    };
    fs::create_dir(root.join("dir")).await.unwrap();
    fs::write(root.join("dir/file"), b"hello").await.unwrap();
    t.note("read", fs::read(slashed("dir/file")).await.map(Bytes));
    t.note("canonicalize", fs::canonicalize(slashed("dir/file")).await);
    t.note("write", fs::write(slashed("dir/new"), b"new").await);
    t.note("create_dir", fs::create_dir(slashed("dir/sub/")).await);
    let renamed = fs::rename(slashed("dir/new"), slashed("dir/sub/moved")).await;
    t.note("rename", renamed);
    t.note("read_dir", names(slashed("dir/sub/")).await);
    t.note("remove_file", fs::remove_file(slashed("dir/file")).await);
    let entries = paths(root.join("dir//")).await;
    t.note("the paths of the entries after two slashes", entries);
    t.note("what is left", tree(&root).await);
}

/// A name is bytes, and need not be text: one that is not UTF-8 is as
/// good as any, and a listing gives its bytes back.
async fn a_name_that_is_not_utf8(t: &mut Transcript) {
    let root = t.root().to_owned();
    let at = |below: &[u8]| root.join(OsStr::from_bytes(below));
    t.note("write", fs::write(at(b"caf\xe9"), b"hello").await);
    t.note("read", fs::read(at(b"caf\xe9")).await.map(Bytes));
    t.note("create_dir", fs::create_dir(at(b"\xff\xfe")).await);
    let renamed = fs::rename(at(b"caf\xe9"), at(b"\xff\xfe/\x80")).await;
    t.note("rename", renamed);
    let target = OsStr::from_bytes(b"\xff\xfe/\x80");
    t.note("symlink", fs::symlink(target, at(b"l\xe9")).await);
    let target = fs::read_link(at(b"l\xe9")).await;
    let target = target.map(|target| Bytes(target.into_os_string().into_vec()));
    t.note("read_link", target);
    t.note("read by the link", fs::read(at(b"l\xe9")).await.map(Bytes));
    let below = |path: PathBuf| {
        let below = path.strip_prefix(&root).ok();
        below.map(|below| Bytes(below.as_os_str().as_bytes().to_owned()))
    };
    let real = fs::canonicalize(at(b"l\xe9")).await;
    t.note("canonicalize, below the scratch directory", real.map(below));
    t.note("the names", raw_names(&root).await);
    let inside = raw_names(at(b"\xff\xfe")).await;
    t.note("the names in the directory", inside);
    let mut entries = fs::read_dir(at(b"\xff\xfe")).await.unwrap();
    let entry = entries.next_entry().await.unwrap().unwrap();
    t.note("the name is text", entry.file_name().into_string().is_ok());
    t.note("metadata of the entry", entry.metadata().await.map(kind));
}

/// A name is any bytes but a slash and a NUL, and names are the same only byte
/// for byte: not across case, nor across the two ways to write an accent.
async fn a_name_is_any_bytes_but_a_slash_and_a_nul(t: &mut Transcript) {
    let root = t.root().to_owned();
    let named = [
        ("three dots", "..."),
        ("a space", " "),
        ("a dash first", "-rf"),
        ("a backslash", "a\\b"),
        ("a new line", "new\nline"),
        ("upper case", "File"),
        ("lower case", "file"),
        ("an accent in one character", "\u{e9}"),
        ("an accent after its letter", "e\u{301}"),
    ];
    for (_, name) in named {
        fs::write(root.join(name), name).await.unwrap();
    }
    t.note("the names", names(&root).await);
    for (label, name) in named {
        t.note(label, fs::read(root.join(name)).await.map(Bytes));
    }
    let read = fs::read(root.join("FILE")).await;
    t.note("another case yet", read.map(Bytes));
}

/// A path that does not start with a slash starts in the working
/// directory, which is the scratch directory here.
async fn a_relative_path_starts_in_the_working_directory(t: &mut Transcript) {
    t.note("write", fs::write("file", b"hello").await);
    let read = fs::read(t.path("file")).await;
    t.note("read by the whole path", read.map(Bytes));
    t.note("canonicalize", fs::canonicalize("file").await);
    t.note("create_dir_all", fs::create_dir_all("dir/sub").await);
    t.note("rename", fs::rename("file", "dir/sub/moved").await);
    t.note("what is left", tree(t.root()).await);
}

/// A relative path finds what is in the working directory, and a listing by
/// one names its entries by it. A dot alone is that directory.
async fn a_relative_path_finds_what_is_there(t: &mut Transcript) {
    fs::create_dir(t.path("dir")).await.unwrap();
    fs::write(t.path("dir/file"), b"hello").await.unwrap();
    t.note("read", fs::read("dir/file").await.map(Bytes));
    t.note("try_exists", fs::try_exists("dir/file").await);
    t.note("the entries of its directory", paths("dir").await);
    t.note("and with a dot first", paths("./dir").await);
    t.note("canonicalize a dot", fs::canonicalize(".").await);
    let back = Path::new("..").join(t.root().file_name().unwrap());
    t.note("up by two dots and back down", fs::canonicalize(back).await);
}

/// A tree three hundred directories deep is made by one call, and removed
/// by one.
async fn a_deep_tree_is_made_and_removed_by_one_call(t: &mut Transcript) {
    let root = t.root().to_owned();
    let down = |levels: usize| root.join("d/".repeat(levels));
    t.note("create_dir_all", fs::create_dir_all(down(300)).await);
    t.note("the last of them", fs::metadata(down(300)).await.map(kind));
    t.note("one more", fs::metadata(down(301)).await.map(kind));
    let file = down(300).join("file");
    t.note("write there", fs::write(&file, b"hello").await);
    let up = down(300).join("../".repeat(299));
    let real = fs::canonicalize(up).await;
    t.note("canonicalize, back up from there", real);
    t.note("remove_dir half way down", fs::remove_dir(down(150)).await);
    t.note("remove_dir_all", fs::remove_dir_all(down(1)).await);
    t.note("what is left", tree(&root).await);
}

/// Links lead to directories further down than a path from the top can name.
/// What is there works as anywhere, but `canonicalize` has no path to give.
async fn a_tree_deeper_than_a_path_can_name(t: &mut Transcript) {
    let root = t.root().to_owned();
    // Three of the longest names are 768 bytes with their slashes, and a
    // link to the last of them makes the path there a short one again.
    let three = vec![name(LONGEST_NAME); 3].join("/");
    let mut so_far = PathBuf::new();
    for link in ["l1", "l2", "l3", "l4", "l5", "l6"] {
        let target = so_far.join(&three);
        fs::create_dir_all(root.join(&target)).await.unwrap();
        fs::symlink(&target, root.join(link)).await.unwrap();
        so_far = link.into();
    }
    let bottom = root.join("l6");
    t.note("metadata", fs::metadata(&bottom).await.map(kind));
    t.note("write", fs::write(bottom.join("file"), b"hello").await);
    t.note("read", fs::read(bottom.join("file")).await.map(Bytes));
    t.note("read_dir", names(&bottom).await);
    let down = |path: PathBuf| path.as_os_str().len() - root.as_os_str().len();
    let real = fs::canonicalize(root.join("l4")).await;
    t.note("canonicalize what is 3072 bytes down", real.map(down));
    let real = fs::canonicalize(&bottom).await;
    t.note("canonicalize what is 4608 bytes down", real.map(down));
    let removed = fs::remove_dir_all(root.join(name(LONGEST_NAME))).await;
    t.note("remove_dir_all", removed);
    t.note("metadata then", fs::metadata(&bottom).await.map(kind));
    t.note("what is left", names(&root).await);
}

/// `create_dir_all` goes by the path as written: a way round through a missing
/// directory makes that too, and a dot after a missing name makes nothing.
async fn create_dir_all_by_a_path_with_dots(t: &mut Transcript) {
    let root = t.root().to_owned();
    let made = |path: &str| fs::create_dir_all(root.join(path));
    t.note("a way round", made("a/../b").await);
    t.note("a longer way round", made("c/d/../../e").await);
    t.note("a dot on the way", made("f/./g").await);
    t.note("two dots at the end", made("h/..").await);
    t.note("a dot at the end", made("i/.").await);
    let (mut builder, all) = (fs::DirBuilder::new(), root.join("j/./k/../l/"));
    let built = builder.recursive(true).create(all).await;
    t.note("all of it, by a builder", built);
    t.note("what is left", tree(&root).await);
}

cases!(
    the_empty_path_names_nothing,
    a_nul_byte_is_refused_by_every_call,
    a_path_too_long_is_refused_whatever_it_names,
    canonicalize_takes_a_path_of_any_length,
    a_path_of_4095_bytes_is_the_longest,
    an_entry_answers_though_its_path_is_too_long,
    a_name_of_255_bytes_is_the_longest,
    a_name_of_256_bytes_is_too_long,
    the_length_of_a_name_is_counted_in_bytes,
    a_name_too_long_fails_where_the_path_gets_to_it,
    a_path_through_a_file_leads_nowhere,
    a_trailing_slash_after_a_file,
    a_trailing_slash_after_a_directory,
    a_trailing_slash_after_a_name_that_is_free,
    a_dot_is_the_directory_it_is_in,
    two_dots_are_the_directory_above,
    two_dots_go_by_the_tree_not_by_the_text,
    repeated_slashes_count_as_one,
    a_name_that_is_not_utf8,
    a_name_is_any_bytes_but_a_slash_and_a_nul,
    a_relative_path_starts_in_the_working_directory,
    a_relative_path_finds_what_is_there,
    a_deep_tree_is_made_and_removed_by_one_call,
    a_tree_deeper_than_a_path_can_name,
    create_dir_all_by_a_path_with_dots,
);
