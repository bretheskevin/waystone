use std::sync::Mutex;
use waystone_core::path::path_segment;
use waystone_core::users::{User, user_json};
use waystone_sync::testing::MemoryDav;
use waystone_sync::users::{create_user, ensure_user_space, list_users};
use waystone_sync::{Result, SyncError, WebDav};

/// A server root as a real WebDAV server answers: PROPFIND hrefs are absolute paths that repeat
/// the server URL's own path (`/dav/…`) and list the collection itself first. Records writes.
#[derive(Default)]
struct RealisticDav {
    inner: MemoryDav,
    puts: Mutex<Vec<String>>,
    mkdirs: Mutex<Vec<String>>,
}

impl WebDav for RealisticDav {
    fn get(&self, path: &str) -> Result<Option<Vec<u8>>> {
        self.inner.get(path)
    }
    fn put(&self, path: &str, body: Vec<u8>) -> Result<()> {
        self.puts.lock().unwrap().push(path.to_string());
        self.inner.put(path, body)
    }
    fn exists(&self, path: &str) -> Result<bool> {
        self.inner.exists(path)
    }
    fn propfind(&self, path: &str) -> Result<Vec<String>> {
        let children = self.inner.propfind(path)?;
        if children.is_empty() {
            return Ok(vec![]);
        }
        let mut out = vec![format!("/dav/{}/", path.trim_end_matches('/'))];
        out.extend(children.into_iter().map(|h| format!("/dav/{h}")));
        Ok(out)
    }
    fn mkdir_p(&self, path: &str) -> Result<()> {
        self.mkdirs.lock().unwrap().push(path.to_string());
        self.inner.mkdir_p(path)
    }
}

fn user(slug: &str, name: &str) -> User {
    User {
        slug: slug.to_string(),
        name: name.to_string(),
    }
}

#[test]
fn list_on_an_empty_server_is_empty() {
    assert_eq!(list_users(&MemoryDav::new()).unwrap(), vec![]);
    assert_eq!(list_users(&RealisticDav::default()).unwrap(), vec![]);
}

#[test]
fn list_reads_names_from_user_json() {
    let dav = RealisticDav::default();
    let kevin = path_segment("Kévin");
    dav.inner
        .put(&format!("users/{kevin}/user.json"), user_json("Kévin"))
        .unwrap();
    dav.inner
        .put("users/bob/switch/x/battery/head.json", b"{}".to_vec())
        .unwrap();
    dav.inner
        .put("users/bob/user.json", user_json("Bob"))
        .unwrap();

    assert_eq!(
        list_users(&dav).unwrap(),
        vec![user("bob", "Bob"), user(&kevin, "Kévin")]
    );
}

#[test]
fn list_falls_back_to_the_slug_without_user_json() {
    let dav = RealisticDav::default();
    dav.inner
        .put("users/carol/switch/x/battery/head.json", b"{}".to_vec())
        .unwrap();
    dav.inner
        .put("users/dave/user.json", b"garbage".to_vec())
        .unwrap();

    assert_eq!(
        list_users(&dav).unwrap(),
        vec![user("carol", "carol"), user("dave", "dave")]
    );
}

#[test]
fn list_sorts_by_name_case_insensitively_then_slug() {
    let dav = MemoryDav::new();
    for (slug, name) in [
        ("z1", "alice"),
        ("a1", "Bob"),
        ("b2", "Alice"),
        ("a2", "Alice"),
    ] {
        dav.put(&format!("users/{slug}/user.json"), user_json(name))
            .unwrap();
    }

    let names: Vec<(String, String)> = list_users(&dav)
        .unwrap()
        .into_iter()
        .map(|u| (u.name, u.slug))
        .collect();
    assert_eq!(
        names,
        vec![
            ("Alice".into(), "a2".into()),
            ("Alice".into(), "b2".into()),
            ("alice".into(), "z1".into()),
            ("Bob".into(), "a1".into()),
        ]
    );
}

#[test]
fn list_keeps_a_user_named_like_the_users_dir() {
    let dav = RealisticDav::default();
    dav.inner
        .put("users/users/user.json", user_json("users"))
        .unwrap();

    assert_eq!(list_users(&dav).unwrap(), vec![user("users", "users")]);
}

#[test]
fn create_new_user_makes_the_folder_and_writes_user_json() {
    let dav = RealisticDav::default();

    let created = create_user(&dav, "  Kévin ").unwrap();

    let slug = path_segment("Kévin");
    assert_eq!(created, user(&slug, "Kévin"));
    assert_eq!(*dav.mkdirs.lock().unwrap(), vec![format!("users/{slug}")]);
    assert_eq!(
        dav.inner.read(&format!("users/{slug}/user.json")),
        Some(user_json("Kévin"))
    );
    assert_eq!(list_users(&dav).unwrap(), vec![created]);
}

#[test]
fn create_existing_user_joins_it_without_writing() {
    let dav = RealisticDav::default();
    dav.inner
        .put("users/kevin/user.json", user_json("kevin (stored)"))
        .unwrap();

    let joined = create_user(&dav, "kevin").unwrap();

    assert_eq!(joined, user("kevin", "kevin (stored)"));
    assert!(dav.puts.lock().unwrap().is_empty());
}

#[test]
fn create_with_a_blank_name_fails() {
    let dav = RealisticDav::default();
    for name in ["", "   "] {
        let err = create_user(&dav, name).unwrap_err();
        assert!(
            matches!(&err, SyncError::Invalid(m) if m == "user name must not be empty"),
            "{err}"
        );
    }
    assert!(dav.mkdirs.lock().unwrap().is_empty());
    assert!(dav.puts.lock().unwrap().is_empty());
}

#[test]
fn ensure_user_space_is_idempotent() {
    let dav = RealisticDav::default();

    ensure_user_space(&dav, "kevin").unwrap();
    ensure_user_space(&dav, "kevin").unwrap();

    assert_eq!(
        *dav.mkdirs.lock().unwrap(),
        vec!["users/kevin".to_string(), "users/kevin".to_string()]
    );
    assert!(dav.puts.lock().unwrap().is_empty());
}
