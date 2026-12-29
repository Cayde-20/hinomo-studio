use super::*;
use ed25519_dalek::{Signer, SigningKey};
use std::process::Command;
use zip::write::SimpleFileOptions;

const TAG: &str = "v9.0.0";
fn entry(path: &str, data: &[u8]) -> Entry {
    Entry {
        path: path.into(),
        size: data.len() as u64,
        sha256: hash(data),
    }
}

fn package(paths: &[&str]) -> (Manifest, Vec<u8>) {
    let name = format!("HinomoStudio-{TAG}-windows-x64-portable");
    let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
    for path in paths {
        zip.start_file(format!("{name}/{path}"), SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"test").unwrap();
    }
    let bytes = zip.finish().unwrap().into_inner();
    (
        Manifest {
            manifest_version: 1,
            product_id: "hinomo-studio".into(),
            platform: "windows-x64-portable".into(),
            version: "9.0.0".into(),
            tag: TAG.into(),
            key_id: "ci".into(),
            published_at: "2026-01-01T00:00:00Z".into(),
            min_updater_version: CURRENT.into(),
            zip_filename: format!("{name}.zip"),
            zip_size: bytes.len() as u64,
            zip_sha256: hash(&bytes),
            files: paths.iter().map(|p| entry(p, b"test")).collect(),
        },
        bytes,
    )
}

#[test]
fn signed_bytes_key_and_version_floor() {
    let key = SigningKey::from_bytes(
        &ring::rand::generate(&ring::rand::SystemRandom::new())
            .unwrap()
            .expose(),
    );
    let keys = BTreeMap::from([("ci".to_owned(), hex(key.verifying_key().as_bytes()))]);
    let (mut m, _) = package(&[EXE, "engines/new.py"]);
    let mut bytes = serde_json::to_vec(&m).unwrap();
    let sig = key.sign(&bytes).to_bytes();
    assert!(verify(&bytes, &sig, TAG, CURRENT, &keys).is_ok());
    assert!(verify(&bytes, &[], TAG, CURRENT, &keys).is_err());
    assert!(verify(&[], &sig, TAG, CURRENT, &keys).is_err());
    assert!(verify(&bytes, &sig, TAG, CURRENT, &super::keys()).is_err());
    assert!(verify(&bytes, &sig, TAG, "10.0.0", &keys).is_err());
    assert!(verify(
        &bytes,
        &sig,
        TAG,
        CURRENT,
        &BTreeMap::from([("ci".into(), "aa".repeat(32))])
    )
    .is_err());
    bytes.push(b' ');
    assert!(verify(&bytes, &sig, TAG, CURRENT, &keys).is_err());
    for v in [CURRENT, "1.2.2", "01.3.0", "9.0.0/evil"] {
        m.version = v.into();
        m.tag = format!("v{v}");
        m.zip_filename = format!("HinomoStudio-{}-windows-x64-portable.zip", m.tag);
        let bytes = serde_json::to_vec(&m).unwrap();
        assert!(verify(&bytes, &key.sign(&bytes).to_bytes(), &m.tag, CURRENT, &keys).is_err());
    }
}

#[test]
fn zip_policy_rejects_unsafe_names_and_collisions() {
    for path in [
        "../bad",
        "engines/../x",
        "engines/C:x",
        "C:/a",
        "/absolute",
        r"\\share\x",
        "engines//file",
        "engines/PRN.txt",
        "engines/lpt1",
        "engines/a.",
        "engines/a ",
        "engines/a.exe:ads",
        "portable.txt",
        "data/jobs",
        "other.exe",
        "engines/COM¹.log",
    ] {
        assert!(!path_ok(path), "{path}");
    }
    let tmp = tempfile::tempdir().unwrap();
    let (mut m, mut bytes) = package(&[EXE, "engines/A", "engines/a"]);
    assert!(extract(&bytes, &m, &tmp.path().join("case")).is_err());
    while let Some(i) = bytes.windows(9).position(|w| w == b"engines/A") {
        bytes[i + 8] = b'a';
    }
    m.zip_sha256 = hash(&bytes);
    assert!(extract(&bytes, &m, &tmp.path().join("duplicate")).is_err());
}

#[test]
fn zip_hash_attributes_and_contents_are_bound_to_manifest() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut m, bytes) = package(&[EXE, "engines/test"]);
    extract(&bytes, &m, &tmp.path().join("good")).unwrap();
    assert!(extract(&bytes[1..], &m, tmp.path()).is_err());
    for attr in [0x400u32, 0o120777u32 << 16] {
        let mut link = bytes.clone();
        let pos = link.windows(4).position(|w| w == b"PK\x01\x02").unwrap();
        link[pos + 5] = 3;
        link[pos + 38..pos + 42].copy_from_slice(&attr.to_le_bytes());
        m.zip_sha256 = hash(&link);
        assert!(extract(&link, &m, &tmp.path().join(format!("{attr}"))).is_err());
    }
    m.zip_sha256 = hash(&bytes);
    m.files[0].sha256 = hash(b"bad");
    assert!(extract(&bytes, &m, tmp.path()).is_err());
    m.files.remove(0);
    assert!(extract(&bytes, &m, tmp.path()).is_err());
}

#[test]
fn user_modifications_and_new_path_collisions_block() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let old = [entry("README.md", b"old")];
    create(&root.join("README.md"), b"edit").unwrap();
    assert_eq!(ownership(root, &old, &[]), Err(Conflict));
    fs::write(root.join("README.md"), b"old").unwrap();
    create(&root.join("engines/custom"), b"mine").unwrap();
    assert_eq!(
        ownership(root, &old, &[entry("engines/custom", b"mine")]),
        Err(Conflict)
    );
    assert!(matches!(
        Transaction::begin(&root.join("README.md"), root, TAG, vec![]),
        Err(Permission)
    ));
}

#[cfg(windows)]
#[test]
fn windows_junction_is_not_a_distribution_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    fs::create_dir(root.join("real")).unwrap();
    let status = Command::new("powershell.exe")
        .current_dir(root)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            "New-Item -ItemType Junction -Path engines -Target (Resolve-Path real).Path | Out-Null",
        ])
        .status()
        .unwrap();
    assert!(status.success());
    assert!(matches!(inspect(&root.join("engines/new")), Err(Security)));
    fs::remove_dir(root.join("engines")).unwrap();
}

#[test]
fn private_and_development_builds_cannot_apply() {
    let privacy = crate::updates::UpdatePrivacy::default();
    let token = privacy.token(false, false);
    privacy.set_private(true);
    assert!(privacy.is_private());
    privacy.set_private(false);
    assert_eq!(privacy.authorize(&token, || Ok(())), Err(Private));
    assert_eq!(preflight(TAG, false), Err(Manual));
}

#[cfg(windows)]
#[test]
fn windows_health_commit_rollback_partial_and_hung_child() {
    use std::time::Instant;
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let src = base.join("mock.rs");
    fs::write(
        &src,
        r#"
 fn main(){
 let mut args=std::env::args().skip(1);
 let mode=args.next().unwrap();
 if mode=="exit"{std::process::exit(1)}
 if mode=="good"{std::fs::write(args.next().unwrap(),std::process::id().to_string()).unwrap();}
 if mode=="old"{std::fs::write("restarted","ok").unwrap();return}
 std::thread::sleep(std::time::Duration::from_millis(800));
 }
 "#,
    )
    .unwrap();
    let exe = base.join("mock.exe");
    assert!(Command::new("rustc")
        .current_dir(base)
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap()
        .success());
    let old = fs::read(&exe).unwrap();
    let mut new = old.clone();
    new.extend_from_slice(b"new version");
    for (mode, expected) in [
        ("good", Phase::Committed),
        ("exit", Phase::RolledBack),
        ("partial", Phase::RolledBack),
        ("hang", Phase::RecoveryRequired),
    ] {
        let root = base.join(mode);
        let home = base.join(format!("{mode}-state"));
        for p in ["portable.txt", "data/jobs", "extra.dat", "engines/custom"] {
            create(&root.join(p), b"user").unwrap();
        }
        create(&root.join(EXE), &old).unwrap();
        create(&root.join("README.md"), b"old").unwrap();
        let owned = vec![entry(EXE, &old), entry("README.md", b"old")];
        let mut tx = Transaction::begin(&root, &home, TAG, owned.clone()).unwrap();
        let dir = tx.dir();
        let stage = dir.join("stage");
        let files = vec![
            entry(EXE, &new),
            entry("README.md", b"new"),
            entry("engines/new", b"x"),
        ];
        create(&stage.join("engines/new"), b"x").unwrap();
        create(&stage.join("README.md"), b"new").unwrap();
        if mode != "partial" {
            create(&stage.join(EXE), &new).unwrap();
        }
        let mut launches = vec![];
        let now = Instant::now();
        let result = tx.apply(
            files,
            |health| {
                launches.push(health);
                let state = Transaction::load(&root, &home).unwrap().unwrap();
                assert_eq!(
                    state.phase,
                    if health {
                        Phase::PendingHealth
                    } else {
                        Phase::RolledBack
                    }
                );
                assert_eq!(
                    fs::read(root.join(EXE)).unwrap(),
                    if health { &new } else { &old }.as_slice()
                );
                Command::new(root.join(EXE))
                    .current_dir(&root)
                    .arg(if health { mode } else { "old" })
                    .arg(dir.join("healthy"))
                    .spawn()
            },
            if mode == "hang" {
                Duration::from_millis(100)
            } else {
                Duration::from_secs(5)
            },
        );
        assert_eq!(
            Transaction::load(&root, &home).unwrap().unwrap().phase,
            expected
        );
        assert_eq!(dir.join("backup").exists(), mode == "hang");
        if expected == Phase::RolledBack {
            assert_eq!(
                launches,
                if mode == "partial" {
                    vec![false]
                } else {
                    vec![true, false]
                }
            );
            assert_eq!(fs::read(root.join("README.md")).unwrap(), b"old");
            assert!(!root.join("engines/new").exists());
            assert!(matches!(
                Transaction::begin(&root, &home, TAG, owned),
                Err(Rollback)
            ));
            while !root.join("restarted").exists() && now.elapsed() < Duration::from_secs(5) {
                std::thread::sleep(Duration::from_millis(20));
            }
            assert!(root.join("restarted").exists());
        } else {
            assert_eq!(launches, [true]);
            assert_eq!(fs::read(root.join(EXE)).unwrap(), new);
        }
        assert_eq!(result.is_err(), mode == "hang");
        for p in ["portable.txt", "data/jobs", "extra.dat", "engines/custom"] {
            assert_eq!(fs::read(root.join(p)).unwrap(), b"user");
        }
    }
    std::thread::sleep(Duration::from_millis(900));
}

#[cfg(windows)]
#[test]
fn windows_parent_handoff_verifies_staged_release_before_exit() {
    const TEST: &str =
        "portable::tests::windows_parent_handoff_verifies_staged_release_before_exit";
    let exe = std::env::current_exe().unwrap();
    if let Ok(id) = std::env::var("HINOMO_FIXTURE_HELPER") {
        let public = std::env::var("HINOMO_FIXTURE_PUBLIC").unwrap();
        windows::run(
            &id,
            &BTreeMap::from([("ci".into(), public)]),
            |root, id, health| {
                assert!(health, "unexpected rollback");
                launch(root, id, true)
            },
        )
        .unwrap();
        return;
    }
    if std::env::var_os("HINOMO_FIXTURE_PARENT").is_some() {
        let _lease = startup().unwrap().unwrap();
        let (root, home) = locations(&exe).unwrap();
        let mut tx = Transaction::begin(&root, &home, TAG, inventory(&exe).unwrap()).unwrap();
        let dir = tx.dir();
        let mut manifest = package(&[EXE]).0;
        let new = fs::read(root.parent().unwrap().join("new.exe")).unwrap();
        manifest.files = vec![entry(EXE, &new), entry("README.md", b"replacement")];
        for e in &manifest.files {
            create(
                &dir.join("stage").join(&e.path),
                if e.path == EXE { &new } else { b"replacement" },
            )
            .unwrap();
        }
        let key = SigningKey::from_bytes(
            &ring::rand::generate(&ring::rand::SystemRandom::new())
                .unwrap()
                .expose(),
        );
        let bytes = serde_json::to_vec(&manifest).unwrap();
        create(&dir.join(MANIFEST), &bytes).unwrap();
        create(&dir.join(SIG), &key.sign(&bytes).to_bytes()).unwrap();
        tx.highest = manifest.version;
        tx.transition(Phase::Quiescing).unwrap();
        let helper = dir.join(EXE);
        fs::copy(&exe, &helper).unwrap();
        let mut child = Command::new(helper)
            .current_dir(&dir)
            .args(["--exact", TEST, "--nocapture"])
            .stdout(std::process::Stdio::null())
            .env("HINOMO_FIXTURE_HELPER", &tx.id)
            .env("HINOMO_FIXTURE_PUBLIC", hex(key.verifying_key().as_bytes()))
            .spawn()
            .unwrap();
        for _ in 0..300 {
            assert!(child.try_wait().unwrap().is_none());
            if dir.join("ready").exists() {
                ownership(&root, &tx.old, &manifest.files).unwrap();
                create(&dir.join("go"), tx.id.as_bytes()).unwrap();
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        panic!("helper did not acknowledge parent")
    }
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path();
    let root = base.join("install");
    for (path, _, _) in OWNED {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .join(path);
        create(&root.join(path), &fs::read(source).unwrap()).unwrap();
    }
    let parent = root.join(EXE);
    fs::copy(&exe, &parent).unwrap();
    let source = base.join("new.rs");
    fs::write(
        &source,
        r#"
 fn main(){
 let id=std::env::args().nth(2).unwrap();
 let dir=std::env::current_exe().unwrap().parent().unwrap().to_owned();
 let state=dir.parent().unwrap().join("local/HinomoStudioUpdater");
 let home=std::fs::read_dir(state).unwrap().next().unwrap().unwrap().path();
 std::fs::write(home.join(format!("tx-{id}/healthy")),std::process::id().to_string()).unwrap();
 std::thread::sleep(std::time::Duration::from_millis(450));
 }
 "#,
    )
    .unwrap();
    assert!(Command::new("rustc")
        .current_dir(base)
        .arg(source)
        .args(["-o", "new.exe"])
        .status()
        .unwrap()
        .success());
    assert!(Command::new(&parent)
        .current_dir(&root)
        .args(["--exact", TEST, "--nocapture"])
        .stdout(std::process::Stdio::null())
        .env("LOCALAPPDATA", base.join("local"))
        .env("HINOMO_FIXTURE_PARENT", "1")
        .status()
        .unwrap()
        .success());
    let home = fs::read_dir(base.join("local/HinomoStudioUpdater"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    for _ in 0..300 {
        let state = Transaction::load(&root, &home).unwrap().unwrap();
        if state.phase == Phase::Committed {
            assert_eq!(fs::read(root.join("README.md")).unwrap(), b"replacement");
            assert!(!root.join("NOTICE").exists());
            std::thread::sleep(Duration::from_millis(550));
            return;
        }
        assert!(
            !matches!(state.phase, Phase::RolledBack | Phase::RecoveryRequired),
            "{:?}",
            state.phase
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    panic!("handoff failed")
}
