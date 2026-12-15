//! Commit verified data on the destination volume without replacing an existing file.
use std::{fs, io, path::Path};
use tempfile::TempPath;

pub fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    // The caller owns this input, including on error. Do not remove a staged
    // file when a concurrent download wins the destination name.
    let mut path = TempPath::try_from_path(from)?;
    path.disable_cleanup(true);
    match path.persist_noclobber(to) {
        Ok(()) => Ok(()),
        #[cfg(unix)]
        Err(e) if e.error.kind() == io::ErrorKind::Unsupported => reserved_move(from, to),
        Err(e) => Err(e.error),
    }
}

// Some removable volumes support neither hard links nor RENAME_EXCL. Reserve
// a fresh destination name on that volume before committing the staged item.
// Never merge directories or remove an unexpected entry on a failed rename.
#[cfg(unix)]
fn reserved_move(from: &Path, to: &Path) -> io::Result<()> {
    use std::os::unix::fs::MetadataExt;
    let dir = fs::symlink_metadata(from)?.is_dir();
    let reservation = if dir {
        fs::create_dir(to)?;
        fs::File::open(to)?
    } else {
        fs::File::create_new(to)?
    };
    let ours = reservation.metadata()?;
    let owns_name = || {
        fs::symlink_metadata(to).is_ok_and(|now| {
            now.dev() == ours.dev()
                && now.ino() == ours.ino()
                && (dir && now.is_dir() || !dir && now.is_file() && now.len() == 0)
        })
    };
    if !owns_name() {
        return Err(io::ErrorKind::AlreadyExists.into());
    }
    let result = fs::rename(from, to);
    if result.is_err() && owns_name() {
        if dir {
            let _ = fs::remove_dir(to);
        } else {
            let _ = fs::remove_file(to);
        }
    }
    result
}

pub fn commit_temp(temp: tempfile::NamedTempFile, path: &Path) -> io::Result<()> {
    let mut staged = temp.into_temp_path();
    move_new(staged.as_ref(), path)?;
    staged.disable_cleanup(true);
    Ok(())
}

fn cannot_link(e: &io::Error) -> bool {
    matches!(
        e.kind(),
        io::ErrorKind::Unsupported | io::ErrorKind::PermissionDenied | io::ErrorKind::InvalidInput
    ) || (cfg!(windows) && matches!(e.raw_os_error(), Some(1 | 50)))
}

pub fn file(from: &Path, to: &Path) -> io::Result<()> {
    match fs::hard_link(from, to) {
        // On drives without hard links, use an exclusive same-volume move.
        Err(e) if cannot_link(&e) => move_new(from, to),
        result => result,
    }
}

pub fn stage_member(from: &Path, to: &Path, expected: u64) -> io::Result<()> {
    match fs::hard_link(from, to) {
        // Retain all source files until the entire directory is ready.
        Err(e) if cannot_link(&e) => copy_member(from, to, expected),
        result => result,
    }
}

fn copy_member(from: &Path, to: &Path, expected: u64) -> io::Result<()> {
    let mut src = fs::File::open(from)?;
    let mut dst = fs::File::create_new(to)?;
    if io::copy(&mut src, &mut dst)? != expected {
        return Err(io::ErrorKind::InvalidData.into());
    }
    dst.sync_all()
}

#[test]
fn no_replace_fallback_keeps_the_source_on_collisions() {
    let root = tempfile::tempdir().unwrap();
    let from = root.path().join("partial");
    let dest = root.path().join("sample.bin");
    fs::write(&from, "input").unwrap();
    fs::write(&dest, "existing").unwrap();
    assert!(move_new(&from, &dest).is_err());
    assert!(copy_member(&from, &dest, 5).is_err());
    assert_eq!(fs::read(&dest).unwrap(), b"existing");
    assert_eq!(fs::read(&from).unwrap(), b"input");
    fs::remove_file(&dest).unwrap();
    copy_member(&from, &dest, 5).unwrap();
    assert_eq!(fs::read(&dest).unwrap(), b"input");
    fs::remove_file(&dest).unwrap();
    move_new(&from, &dest).unwrap();
    assert!(!from.exists());
    assert_eq!(fs::read(&dest).unwrap(), b"input");
}

#[test]
fn directory_publication_never_merges_into_an_existing_directory() {
    let root = tempfile::tempdir().unwrap();
    let staged = root.path().join("staging");
    let target = root.path().join("final");
    fs::create_dir(&staged).unwrap();
    fs::create_dir(&target).unwrap();
    fs::write(staged.join("one"), "payload").unwrap();
    assert!(move_new(&staged, &target).is_err());
    assert!(!target.join("one").exists());
    fs::remove_dir(&target).unwrap();
    move_new(&staged, &target).unwrap();
    assert_eq!(fs::read(target.join("one")).unwrap(), b"payload");
}
