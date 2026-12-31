use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use waystone_mobile::decision::{ConflictPolicy, PushOutcome, SyncDecision};
use waystone_mobile::error::WaystoneError;
use waystone_mobile::exports::{
    decide_pull, fetch_blob, fold_heads, jksv_normalize, list_history, local_hash, path_segment,
    pull_one, push_one, read_remote_heads,
};
use waystone_mobile::types::{
    Confidence, DeviceHead, FileEntry, NormalizedSave, RawFileEntry, RawTree,
};
use waystone_mobile::webdav::WebDav;

struct MockWebDav {
    store: Mutex<HashMap<String, Vec<u8>>>,
}

impl MockWebDav {
    fn new() -> Self {
        Self {
            store: Mutex::new(HashMap::new()),
        }
    }
}

impl WebDav for MockWebDav {
    fn get(&self, path: String) -> Result<Option<Vec<u8>>, WaystoneError> {
        Ok(self.store.lock().unwrap().get(&path).cloned())
    }

    fn put(&self, path: String, body: Vec<u8>) -> Result<(), WaystoneError> {
        self.store.lock().unwrap().insert(path, body);
        Ok(())
    }

    fn exists(&self, path: String) -> Result<bool, WaystoneError> {
        Ok(self.store.lock().unwrap().contains_key(&path))
    }

    fn propfind(&self, path: String) -> Result<Vec<String>, WaystoneError> {
        let store = self.store.lock().unwrap();
        let prefix = if path.ends_with('/') {
            path.clone()
        } else {
            format!("{}/", path)
        };
        let mut hrefs: Vec<String> = store
            .keys()
            .filter(|k| k.starts_with(&prefix) && k[prefix.len()..].find('/').is_none())
            .cloned()
            .collect();
        hrefs.sort();
        Ok(hrefs)
    }

    fn mkdir_p(&self, _path: String) -> Result<(), WaystoneError> {
        Ok(())
    }
}

fn make_mobile_save(content: &[u8], mtime: &str) -> NormalizedSave {
    NormalizedSave {
        source: "jksv".into(),
        system: "switch".into(),
        game_key: "TEST_GAME".into(),
        display_name: "Test Game".into(),
        title_id: Some("TEST_GAME".into()),
        serial: None,
        rom_crc: None,
        confidence: Confidence::Strong,
        slot: "main".into(),
        kind: "native".into(),
        group_key: "switch/TEST_GAME/main".into(),
        portable: true,
        mtime: mtime.into(),
        files: vec![FileEntry {
            path: "save.dat".into(),
            content: content.to_vec(),
        }],
    }
}

#[test]
fn mobile_push_and_pull_round_trip() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());

    let save = make_mobile_save(b"mobile-content", "2026-01-01T00:00:00Z");
    let outcome = push_one(save.clone(), "dev1".into(), Arc::clone(&dav)).unwrap();
    assert!(matches!(outcome, PushOutcome::Pushed));

    let save_v2 = make_mobile_save(b"updated-content", "2026-01-02T00:00:00Z");
    push_one(save_v2, "dev1".into(), Arc::clone(&dav)).unwrap();

    let pull_result = pull_one(
        save.clone(),
        "dev2".into(),
        Arc::clone(&dav),
        ConflictPolicy::NewestWins,
    )
    .unwrap();

    match &pull_result.decision {
        SyncDecision::Pull { .. } | SyncDecision::ConflictResolved { .. } => {}
        other => panic!("expected Pull or ConflictResolved, got {:?}", other),
    }
    let files = pull_result.files.expect("should have pulled files");
    let save_file = files
        .iter()
        .find(|f| f.path == "save.dat")
        .expect("save.dat");
    assert_eq!(save_file.content, b"updated-content");
}

fn make_jksv_raw() -> RawTree {
    RawTree {
        files: vec![RawFileEntry {
            path: "TestGame - 0100AAAA00001000/slot0/data.sav".into(),
            content: vec![0xCA, 0xFE],
        }],
    }
}

#[test]
fn jksv_normalize_produces_saves() {
    let saves = jksv_normalize("switch".into(), make_jksv_raw()).unwrap();
    assert_eq!(saves.len(), 1);
    assert_eq!(saves[0].system, "switch");
    assert_eq!(saves[0].slot, "slot0");
    assert!(!saves[0].files.is_empty());
}

#[test]
fn push_blob_existed_on_second_identical_push() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());
    let save = make_mobile_save(b"same-content", "2026-01-01T00:00:00Z");

    let first = push_one(save.clone(), "dev1".into(), Arc::clone(&dav)).unwrap();
    assert!(matches!(first, PushOutcome::Pushed));

    let second = push_one(save.clone(), "dev1".into(), Arc::clone(&dav)).unwrap();
    assert!(matches!(second, PushOutcome::BlobExisted));
}

#[test]
fn pull_in_sync_when_already_up_to_date() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());
    let save = make_mobile_save(b"same-content", "2026-01-01T00:00:00Z");

    push_one(save.clone(), "dev1".into(), Arc::clone(&dav)).unwrap();

    let result = pull_one(
        save.clone(),
        "dev1".into(),
        Arc::clone(&dav),
        ConflictPolicy::NewestWins,
    )
    .unwrap();
    assert!(matches!(result.decision, SyncDecision::InSync));
    assert!(result.files.is_none());
}

// Fix 1: parse_system must error on unknown system strings.
#[test]
fn parse_system_errors_on_unknown_system() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());
    let mut save = make_mobile_save(b"content", "2026-01-01T00:00:00Z");
    save.system = "megadrive".into();
    let result = push_one(save, "dev1".into(), dav);
    assert!(matches!(result, Err(WaystoneError::InvalidSystem { .. })));
}

// Fix 2: pull_one must accept an explicit ConflictPolicy parameter.
// Push a newer version with dev1, then pull with dev2 holding an older version.
#[test]
fn pull_one_accepts_conflict_policy_newest_wins() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());

    let old_save = make_mobile_save(b"old-content", "2026-01-01T00:00:00Z");
    push_one(old_save.clone(), "dev1".into(), Arc::clone(&dav)).unwrap();

    let new_save = make_mobile_save(b"new-content", "2026-01-02T00:00:00Z");
    push_one(new_save, "dev1".into(), Arc::clone(&dav)).unwrap();

    let result = pull_one(
        old_save,
        "dev2".into(),
        Arc::clone(&dav),
        ConflictPolicy::NewestWins,
    )
    .unwrap();
    assert!(
        matches!(
            result.decision,
            SyncDecision::Pull { .. } | SyncDecision::ConflictResolved { .. }
        ),
        "expected Pull or ConflictResolved, got {:?}",
        result.decision
    );
}

// Fix 3: jksv_normalize populates confidence from the adapter output (not hardcoded).
// JKSV sets Strong when the directory name is a pure 16-char hex title ID.
#[test]
fn jksv_normalize_populates_confidence_from_adapter() {
    // Pure 16-char hex dir → parse_title_dir extracts title_id → Strong confidence.
    let raw_strong = RawTree {
        files: vec![RawFileEntry {
            path: "0100AAAA00001000/slot0/data.sav".into(),
            content: vec![0xCA, 0xFE],
        }],
    };
    let saves = jksv_normalize("switch".into(), raw_strong).unwrap();
    assert_eq!(saves.len(), 1);
    assert!(
        matches!(saves[0].confidence, Confidence::Strong),
        "expected Strong for pure-hex dir, got {:?}",
        saves[0].confidence
    );
    assert!(saves[0].serial.is_none());
    assert!(saves[0].rom_crc.is_none());

    // Display-name dir → no title_id → Weak confidence.
    let raw_weak = RawTree {
        files: vec![RawFileEntry {
            path: "TestGame/slot0/data.sav".into(),
            content: vec![0xBE, 0xEF],
        }],
    };
    let saves_weak = jksv_normalize("switch".into(), raw_weak).unwrap();
    assert_eq!(saves_weak.len(), 1);
    assert!(
        matches!(saves_weak[0].confidence, Confidence::Weak),
        "expected Weak for name-only dir, got {:?}",
        saves_weak[0].confidence
    );
}

#[test]
fn read_remote_heads_lists_device_heads() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());
    let save = jksv_normalize("switch".into(), make_jksv_raw())
        .unwrap()
        .pop()
        .unwrap();

    push_one(save.clone(), "dev1".into(), Arc::clone(&dav)).unwrap();

    let heads = read_remote_heads(save.clone(), Arc::clone(&dav)).unwrap();
    assert_eq!(heads.len(), 1);
    assert_eq!(heads[0].device_id, "dev1");
    assert_eq!(heads[0].hash, local_hash(save).unwrap());
}

// History filenames carry push-time (second precision), so the second push
// must land in a later second for newest-first ordering to be observable.
#[test]
fn list_history_returns_newest_first() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());

    let save1 = make_mobile_save(b"history-old", "2026-01-01T00:00:00Z");
    push_one(save1, "dev1".into(), Arc::clone(&dav)).unwrap();
    std::thread::sleep(std::time::Duration::from_secs(1));
    let save2 = make_mobile_save(b"history-new", "2026-01-02T00:00:00Z");
    push_one(save2.clone(), "dev2".into(), Arc::clone(&dav)).unwrap();

    let entries = list_history(save2.clone(), Arc::clone(&dav)).unwrap();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].timestamp >= entries[1].timestamp);
    assert_eq!(entries[0].device_id, "dev2");
    assert_eq!(entries[0].hash, local_hash(save2).unwrap());
}

#[test]
fn fetch_blob_hit_and_miss() {
    let dav: Arc<dyn WebDav> = Arc::new(MockWebDav::new());
    let save = make_mobile_save(b"blob-content", "2026-01-01T00:00:00Z");
    let hash = local_hash(save.clone()).unwrap();

    let miss = fetch_blob(save.clone(), hash.clone(), Arc::clone(&dav));
    assert!(
        miss.unwrap_err().to_string().contains("blob not found"),
        "expected BlobNotFound message"
    );

    push_one(save.clone(), "dev1".into(), Arc::clone(&dav)).unwrap();
    let zip = fetch_blob(save, hash.clone(), Arc::clone(&dav)).unwrap();
    assert_eq!(waystone_core::packaging::content_hash(&zip), hash);
}

#[test]
fn decide_pull_matrix_prompt_and_newest_wins() {
    let heads = vec![DeviceHead {
        device_id: "other".into(),
        hash: "rhash".into(),
        mtime: "2026-01-02T00:00:00Z".into(),
    }];

    let prompt = decide_pull(
        Some("lhash".into()),
        "2026-01-01T00:00:00Z".into(),
        heads.clone(),
        "me".into(),
        ConflictPolicy::Prompt,
    )
    .unwrap();
    assert!(
        matches!(prompt, SyncDecision::ConflictNeedsInput { .. }),
        "expected ConflictNeedsInput, got {:?}",
        prompt
    );

    let newest = decide_pull(
        Some("lhash".into()),
        "2026-01-01T00:00:00Z".into(),
        heads.clone(),
        "me".into(),
        ConflictPolicy::NewestWins,
    )
    .unwrap();
    match newest {
        SyncDecision::ConflictResolved { winner, .. } => assert_eq!(winner, "remote"),
        other => panic!("expected ConflictResolved, got {:?}", other),
    }

    let in_sync = decide_pull(
        Some("rhash".into()),
        "2026-01-01T00:00:00Z".into(),
        heads,
        "me".into(),
        ConflictPolicy::Prompt,
    )
    .unwrap();
    assert!(
        matches!(in_sync, SyncDecision::InSync),
        "expected InSync, got {:?}",
        in_sync
    );
}

#[test]
fn fold_heads_picks_newest_mtime() {
    let heads = vec![
        DeviceHead {
            device_id: "a".into(),
            hash: "old".into(),
            mtime: "2026-01-01T00:00:00Z".into(),
        },
        DeviceHead {
            device_id: "b".into(),
            hash: "new".into(),
            mtime: "2026-01-02T00:00:00Z".into(),
        },
    ];
    let merged = fold_heads(heads).expect("merged head");
    assert_eq!(merged.hash, "new");
    assert!(fold_heads(vec![]).is_none());
}

#[test]
fn path_segment_matches_the_cross_device_contract() {
    assert_eq!(
        path_segment("Pokemon Emerald (U)".into()),
        "Pokemon_Emerald_U-3531057c"
    );
    assert_eq!(path_segment("TEST_GAME".into()), "TEST_GAME");
}

#[test]
fn push_stores_a_plain_zip_blob_and_no_keys_json() {
    let mock = Arc::new(MockWebDav::new());
    let dav: Arc<dyn WebDav> = mock.clone();
    let save = make_mobile_save(b"plain-content", "2026-01-01T00:00:00Z");
    let hash = local_hash(save.clone()).unwrap();
    push_one(save, "dev1".into(), dav).unwrap();

    let store = mock.store.lock().unwrap();
    let blob_key = store
        .keys()
        .find(|k| k.ends_with(&format!("/blobs/{hash}.zip")))
        .expect("blob stored under blobs/<sha256>.zip");
    assert_eq!(
        waystone_core::packaging::content_hash(&store[blob_key]),
        hash
    );
    assert!(!store.keys().any(|k| k.contains("keys.json")));
}
