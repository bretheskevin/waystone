use waystone_core::conflict::SyncDecision;
use waystone_core::crypto::Vault;
use waystone_core::model::*;
use waystone_sync::PushOutcome;
use waystone_sync::testing::MemoryDav;

fn make_test_save(content: &[u8], mtime: &str) -> NormalizedSave {
    NormalizedSave {
        id: SaveId {
            source: "jksv".into(),
            system: SystemId::Switch,
            game: GameRef {
                key: "TEST_GAME".into(),
                display_name: "Test Game".into(),
                confidence: Confidence::Strong,
                title_id: Some("TEST_GAME".into()),
                serial: None,
                rom_crc: None,
            },
            slot: "main".into(),
            kind: SaveKind::Native,
        },
        group_key: "switch/TEST_GAME/main".into(),
        portable: true,
        mtime: mtime.into(),
        files: vec![("save.dat".into(), content.to_vec())],
    }
}

#[test]
fn push_one_creates_blob_head_and_history() {
    let (vault, _) = Vault::init("test-pass").unwrap();
    let dav = MemoryDav::new();
    let save = make_test_save(b"hello-world", "2026-01-01T00:00:00Z");

    let outcome = waystone_sync::push_one(&vault, &save, "dev1", &dav).unwrap();
    assert!(matches!(outcome, PushOutcome::Pushed));

    let keys = dav.keys();
    assert!(
        keys.iter().any(|k| k.contains("/blobs/")),
        "must create a blob: {keys:?}"
    );
    assert!(
        keys.iter().any(|k| k.contains("/heads/dev1.json")),
        "must create a head: {keys:?}"
    );
    assert!(
        keys.iter().any(|k| k.contains("/history/")),
        "must create a history entry: {keys:?}"
    );
}

#[test]
fn read_remote_heads_after_push() {
    let (vault, _) = Vault::init("test-pass").unwrap();
    let dav = MemoryDav::new();
    let save = make_test_save(b"content-a", "2026-01-01T00:00:00Z");

    waystone_sync::push_one(&vault, &save, "dev1", &dav).unwrap();

    let heads = waystone_sync::read_remote_heads(&vault, &save, &dav).unwrap();
    assert_eq!(heads.len(), 1);
    assert_eq!(heads[0].device_id, "dev1");
}

#[test]
fn pull_one_returns_files_when_remote_is_newer() {
    let (vault, _) = Vault::init("test-pass").unwrap();
    let dav = MemoryDav::new();

    let save_v1 = make_test_save(b"old-content", "2026-01-01T00:00:00Z");
    waystone_sync::push_one(&vault, &save_v1, "dev1", &dav).unwrap();
    waystone_sync::push_one(&vault, &save_v1, "dev2", &dav).unwrap();

    let save_v2 = make_test_save(b"new-content", "2026-01-02T00:00:00Z");
    waystone_sync::push_one(&vault, &save_v2, "dev1", &dav).unwrap();

    let outcome = waystone_sync::pull_one(
        &vault,
        &save_v1,
        "dev2",
        waystone_core::conflict::ConflictPolicy::NewestWins,
        &dav,
    )
    .unwrap();

    assert!(
        matches!(outcome.decision, SyncDecision::Pull { .. }),
        "expected Pull, got {:?}",
        outcome.decision
    );
    let files = outcome.files.expect("pull should return files");
    let save_file = files
        .iter()
        .find(|(p, _)| p == "save.dat")
        .expect("save.dat");
    assert_eq!(save_file.1, b"new-content");
}

#[test]
fn two_device_push_pull_round_trip() {
    let (vault1, _) = Vault::init("round-trip-pass").unwrap();
    let keys_json = vault1.keys_json().unwrap();
    let vault2 = Vault::unlock_with_passphrase("round-trip-pass", &keys_json).unwrap();
    let dav = MemoryDav::new();

    let save_old = make_test_save(b"shared-initial-save", "2026-01-01T00:00:00Z");

    waystone_sync::push_one(&vault1, &save_old, "device-1", &dav).unwrap();
    waystone_sync::push_one(&vault2, &save_old, "device-2", &dav).unwrap();

    let save_new = make_test_save(b"device1-progress-content", "2026-01-02T00:00:00Z");
    waystone_sync::push_one(&vault1, &save_new, "device-1", &dav).unwrap();

    let outcome = waystone_sync::pull_one(
        &vault2,
        &save_old,
        "device-2",
        waystone_core::conflict::ConflictPolicy::NewestWins,
        &dav,
    )
    .unwrap();

    let hash = match &outcome.decision {
        SyncDecision::Pull { head_hash } => head_hash.clone(),
        SyncDecision::ConflictResolved {
            winner: waystone_core::conflict::ConflictWinner::Remote,
            ..
        } => {
            let heads = waystone_sync::read_remote_heads(&vault2, &save_old, &dav).unwrap();
            waystone_core::conflict::fold_heads(&heads).unwrap().hash
        }
        other => panic!("expected Pull or ConflictResolved(Remote), got {:?}", other),
    };
    assert!(!hash.is_empty());

    let files = outcome.files.expect("should have pulled files");
    let save_file = files
        .iter()
        .find(|(p, _)| p == "save.dat")
        .expect("save.dat");
    assert_eq!(
        save_file.1, b"device1-progress-content",
        "device-2 should have received device-1's updated save"
    );
}

#[test]
fn conflict_needs_input_when_both_devices_diverged() {
    let (vault, _) = Vault::init("conflict-pass").unwrap();
    let dav = MemoryDav::new();

    let base_save = make_test_save(b"base-content", "2026-01-01T00:00:00Z");
    waystone_sync::push_one(&vault, &base_save, "dev1", &dav).unwrap();
    waystone_sync::push_one(&vault, &base_save, "dev2", &dav).unwrap();

    let dev1_save = make_test_save(b"dev1-changed", "2026-01-02T00:00:00Z");
    waystone_sync::push_one(&vault, &dev1_save, "dev1", &dav).unwrap();

    let dev2_save = make_test_save(b"dev2-changed", "2026-01-03T00:00:00Z");

    let outcome = waystone_sync::pull_one(
        &vault,
        &dev2_save,
        "dev2",
        waystone_core::conflict::ConflictPolicy::Prompt,
        &dav,
    )
    .unwrap();

    assert!(
        matches!(outcome.decision, SyncDecision::ConflictNeedsInput { .. }),
        "expected ConflictNeedsInput, got {:?}",
        outcome.decision
    );
    assert!(outcome.files.is_none(), "no files when conflict unresolved");
}

#[test]
fn list_history_after_push() {
    let (vault, _) = Vault::init("test-pass").unwrap();
    let dav = MemoryDav::new();

    // Use distinct device_ids so the history filenames ({ts}-{device_id}.json) differ
    // even when both pushes land within the same clock-second.
    let save_v1 = make_test_save(b"content-v1", "2026-01-01T00:00:00Z");
    waystone_sync::push_one(&vault, &save_v1, "dev1", &dav).unwrap();

    let save_v2 = make_test_save(b"content-v2", "2026-01-02T00:00:00Z");
    waystone_sync::push_one(&vault, &save_v2, "dev2", &dav).unwrap();

    let entries = waystone_sync::list_history(&vault, &save_v1, &dav).unwrap();
    assert_eq!(
        entries.len(),
        2,
        "two pushes should create two history entries"
    );
    assert!(
        entries[0].timestamp >= entries[1].timestamp,
        "entries should be sorted newest-first: {} vs {}",
        entries[0].timestamp,
        entries[1].timestamp
    );
    let dev_ids: Vec<&str> = entries.iter().map(|e| e.device_id.as_str()).collect();
    assert!(dev_ids.contains(&"dev1"), "dev1 should appear in history");
    assert!(dev_ids.contains(&"dev2"), "dev2 should appear in history");
    assert_ne!(
        entries[0].hash, entries[1].hash,
        "different content means different hashes"
    );
    assert!(entries[0].timestamp.contains('T'));
    assert!(entries[0].timestamp.ends_with('Z'));
}

/// A server mounted under `/waystone` (`http://host/waystone`): PROPFIND answers with absolute
/// hrefs that repeat the mount, while every other call takes a path relative to the server URL.
struct MountedDav(MemoryDav);

impl waystone_sync::WebDav for MountedDav {
    fn get(&self, path: &str) -> waystone_sync::Result<Option<Vec<u8>>> {
        self.0.get(path)
    }
    fn put(&self, path: &str, body: Vec<u8>) -> waystone_sync::Result<()> {
        self.0.put(path, body)
    }
    fn exists(&self, path: &str) -> waystone_sync::Result<bool> {
        self.0.exists(path)
    }
    fn propfind(&self, path: &str) -> waystone_sync::Result<Vec<String>> {
        let hrefs = self.0.propfind(path)?;
        Ok(hrefs
            .into_iter()
            .map(|h| format!("/waystone/{h}"))
            .collect())
    }
    fn mkdir_p(&self, path: &str) -> waystone_sync::Result<()> {
        self.0.mkdir_p(path)
    }
}

#[test]
fn heads_and_history_are_read_on_a_server_url_with_a_path() {
    let (vault, _) = Vault::init("test-pass").unwrap();
    let dav = MountedDav(MemoryDav::new());
    let save = make_test_save(b"content-a", "2026-01-01T00:00:00Z");
    waystone_sync::push_one(&vault, &save, "dev1", &dav).unwrap();

    let heads = waystone_sync::read_remote_heads(&vault, &save, &dav).unwrap();
    assert_eq!(
        heads.len(),
        1,
        "the absolute head href must resolve under the server URL"
    );
    assert_eq!(heads[0].device_id, "dev1");
    let history = waystone_sync::list_history(&vault, &save, &dav).unwrap();
    assert_eq!(
        history.len(),
        1,
        "the absolute history href must resolve under the server URL"
    );
    assert_eq!(history[0].device_id, "dev1");
}

#[test]
fn json_children_keep_the_collection_and_the_href_name_only() {
    use waystone_sync::orchestration::json_children;
    let hrefs: Vec<String> = [
        "/waystone/a/heads/",
        "/waystone/a/heads/dev1.json",
        "/a/heads/dev2.json",
        "dev3.json",
        "/waystone/a/heads/notes.txt",
    ]
    .map(String::from)
    .to_vec();
    let children: Vec<(&str, String)> = json_children("a/heads", &hrefs).collect();
    assert_eq!(
        children,
        [
            ("dev1.json", "a/heads/dev1.json".to_string()),
            ("dev2.json", "a/heads/dev2.json".to_string()),
            ("dev3.json", "a/heads/dev3.json".to_string()),
        ]
    );
}

#[test]
fn list_history_empty_when_no_push() {
    let (vault, _) = Vault::init("test-pass").unwrap();
    let dav = MemoryDav::new();
    let save = make_test_save(b"content", "2026-01-01T00:00:00Z");

    let entries = waystone_sync::list_history(&vault, &save, &dav).unwrap();
    assert!(entries.is_empty(), "no push means no history");
}

fn plain_switch_save(content: &[u8]) -> NormalizedSave {
    let mut save = make_test_save(content, "2026-01-01T00:00:00Z");
    save.id.game.key = "0100ABC000123000".into();
    save.id.game.title_id = Some("0100ABC000123000".into());
    save.group_key = "switch/0100ABC000123000/main".into();
    save
}

#[test]
fn plain_push_writes_readable_layout() {
    let vault = Vault::plain();
    let dav = MemoryDav::new();
    let save = plain_switch_save(b"plain-save");
    let (entry, zip_bytes) = waystone_core::packaging::package(&save);
    let hash = entry.content.hash;

    waystone_sync::push_one(&vault, &save, "dev1", &dav).unwrap();

    let blob = dav
        .read(&format!("switch/0100ABC000123000/main/blobs/{hash}.zip"))
        .expect("readable blob path");
    assert_eq!(blob, zip_bytes);
    let head: waystone_core::conflict::DeviceHead = serde_json::from_slice(
        &dav.read("switch/0100ABC000123000/main/heads/dev1.json")
            .expect("readable head path"),
    )
    .unwrap();
    assert_eq!(head.hash, hash);
}

#[test]
fn plain_fetch_and_pull_round_trip() {
    let vault = Vault::plain();
    let dav = MemoryDav::new();
    let old = plain_switch_save(b"old");
    waystone_sync::push_one(&vault, &old, "dev1", &dav).unwrap();
    waystone_sync::push_one(&vault, &old, "dev2", &dav).unwrap();
    let mut new = plain_switch_save(b"new");
    new.mtime = "2026-01-02T00:00:00Z".into();
    waystone_sync::push_one(&vault, &new, "dev1", &dav).unwrap();

    let (entry, zip_bytes) = waystone_core::packaging::package(&new);
    let fetched = waystone_sync::fetch_blob(&vault, &old, &entry.content.hash, &dav).unwrap();
    assert_eq!(fetched, zip_bytes);

    let outcome = waystone_sync::pull_one(
        &vault,
        &old,
        "dev2",
        waystone_core::conflict::ConflictPolicy::NewestWins,
        &dav,
    )
    .unwrap();
    let files = outcome.files.expect("should have pulled files");
    assert_eq!(files[0].1, b"new");
}
