use super::*;
use crate::model::{Batch, Library};

fn sample() -> String {
    format!(
        "d4:infod5:filesld6:lengthi1e4:pathl1:aeed4:attr1:p6:lengthi3e4:pathl17:.____padding_file2:14eed6:lengthi2e4:pathl1:beed4:attr1:p6:lengthi2e4:pathl4:.pad1:2eee4:name4:test12:piece lengthi4e6:pieces40:{}ee",
        "x".repeat(40)
    )
}

#[test]
fn payload_indices_survive_padding_and_manual_selection() {
    let raw = sample().into_bytes();
    let hash = format!("{:x}", Sha1::digest(&raw[7..raw.len() - 1]));
    let mut meta = Torrent::parse(raw).unwrap();
    assert_eq!(meta.hash, hash);
    assert_eq!((meta.count, meta.piece_size), (2, 4));
    assert_eq!(meta.manifest().files.len(), 4);
    assert_eq!(meta.selected(), [1, 3]);
    for file in &mut meta.files {
        file.selected = true;
    }
    meta.files[0].selected = false;
    assert_eq!(meta.selected(), [3]);
    meta.files[2].selected = false;
    assert!(meta.selected().is_empty());
}

#[test]
fn repeated_bep47_lengths_keep_distinct_indices() {
    let raw = sample()
        .replace("i1e4:path", "i2e4:path")
        .replace("i3e4:pathl17:.____padding_file2:14", "i2e4:pathl4:.pad1:2");
    let meta = Torrent::parse(raw.as_bytes().to_vec()).unwrap();
    assert_eq!(meta.files[1].path, Path::new(".pad/2"));
    assert_eq!(meta.files[3].path, meta.files[1].path);
    assert_eq!(meta.selected(), [1, 3]);
    assert_eq!(meta.count, 2);
    for duplicate in ["1:a", "1:A"] {
        assert!(Torrent::parse(raw.replace("1:b", duplicate).into_bytes()).is_err());
    }
}

#[test]
fn hidden_path_exception_is_narrow() {
    for (original, replacement) in [
        ("4:.pad1:2", "4:.git1:2"),
        ("4:.pad1:2", "4:.pad1:3"),
        ("4:.pad1:2", "4:.pad2:.."),
        ("4:.pad1:2", "4:.pad3:1/2"),
        ("4:.pad1:2", "4:.pad1:21:x"),
        ("4:.pad1:2", "17:.____padding_file2:14"),
        ("2:14", "2:-1"),
        ("2:14", "2:14e10:path.utf-8l1:x"),
        ("2:14", "2:14e12:symlink pathl1:x"),
        ("1:b", "1:A"),
        ("1:b", "3:CON"),
        ("1:b", "2:.."),
        ("i3e4:path", "i2e4:path"),
    ] {
        let raw = sample().replace(original, replacement);
        assert!(Torrent::parse(raw.into_bytes()).is_err(), "{replacement}");
    }
}

#[test]
fn magnet_resolves_and_publishes_payload_only() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let hash = Torrent::parse(sample().into_bytes())?.hash;
    let input = Batch {
        links: format!("magnet:?xt=urn:btih:{hash}"),
        directory: dir.path().into(),
        paused: false,
        scheduled_at: None,
        mirrors: false,
        torrent: None,
        video: None,
        clips: vec![],
        captions: None,
        name: String::new(),
        checksum: String::new(),
    };
    let mut task = Library::default().prepare(input)?.remove(0);
    let meta = task.part().join("meta");
    fs::create_dir_all(&meta)?;
    fs::write(meta.join(format!("{hash}.torrent")), sample())?;
    Torrent::resolve(&mut task)?;
    assert_eq!(task.peer.as_ref().unwrap().selected, [1, 3]);
    task.peer.as_mut().unwrap().selected = vec![2];
    assert!(Torrent::checked(&mut task).is_err());
    task.peer.as_mut().unwrap().selected.clear();
    let stage = task.part().join("payload/test");
    fs::create_dir_all(stage.join(".pad"))?;
    fs::write(stage.join(".pad/2"), [0; 2])?;
    fs::write(stage.join("a"), b"a")?;
    fs::write(stage.join("b"), b"bb")?;
    Torrent::publish(&mut task, &mut HashSet::new())?;
    assert_eq!(task.done, 3);
    assert_eq!(fs::read_dir(task.path())?.count(), 2);
    assert!(!task.path().join(".pad").exists());
    Ok(())
}
