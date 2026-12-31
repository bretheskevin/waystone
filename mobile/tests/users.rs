use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};
use waystone_mobile::error::WaystoneError;
use waystone_mobile::exports::{
    create_user, ensure_user_space, list_users, user_base_url, user_slug,
};
use waystone_mobile::types::User;
use waystone_mobile::webdav::WebDav;

/// Root dav: files plus the folders MKCOL made; PROPFIND lists a folder's direct children.
#[derive(Default)]
struct RootDav {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    dirs: Mutex<BTreeSet<String>>,
}

impl WebDav for RootDav {
    fn get(&self, path: String) -> Result<Option<Vec<u8>>, WaystoneError> {
        Ok(self.files.lock().unwrap().get(&path).cloned())
    }

    fn put(&self, path: String, body: Vec<u8>) -> Result<(), WaystoneError> {
        self.files.lock().unwrap().insert(path, body);
        Ok(())
    }

    fn exists(&self, path: String) -> Result<bool, WaystoneError> {
        Ok(self.files.lock().unwrap().contains_key(&path)
            || self.dirs.lock().unwrap().contains(&path))
    }

    fn propfind(&self, path: String) -> Result<Vec<String>, WaystoneError> {
        let prefix = format!("{}/", path.trim_end_matches('/'));
        let dirs = self.dirs.lock().unwrap();
        let mut out: Vec<String> = vec![format!("/{prefix}")];
        out.extend(
            dirs.iter()
                .filter_map(|d| d.strip_prefix(&prefix))
                .filter(|rest| !rest.contains('/'))
                .map(|rest| format!("/{prefix}{rest}/")),
        );
        Ok(out)
    }

    fn mkdir_p(&self, path: String) -> Result<(), WaystoneError> {
        let mut dirs = self.dirs.lock().unwrap();
        let mut acc = String::new();
        for seg in path.split('/').filter(|s| !s.is_empty()) {
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            dirs.insert(acc.clone());
        }
        Ok(())
    }
}

fn dav() -> (Arc<RootDav>, Arc<dyn WebDav>) {
    let d = Arc::new(RootDav::default());
    let as_dyn: Arc<dyn WebDav> = d.clone();
    (d, as_dyn)
}

#[test]
fn user_slug_of_blank_is_none() {
    assert_eq!(user_slug("  ".into()), None);
    assert_eq!(user_slug(" bob ".into()).as_deref(), Some("bob"));
}

#[test]
fn user_base_url_appends_users_slug() {
    assert_eq!(
        user_base_url("https://h/dav/".into(), "bob".into()),
        "https://h/dav/users/bob"
    );
}

#[test]
fn create_then_list_returns_the_user() {
    let (_, d) = dav();
    let created = create_user(d.clone(), "Bob".into()).unwrap();
    assert_eq!(
        created,
        User {
            slug: "Bob".into(),
            name: "Bob".into()
        }
    );
    let users = list_users(d).unwrap();
    assert_eq!(users, vec![created]);
}

#[test]
fn create_joins_an_existing_user() {
    let (_, d) = dav();
    create_user(d.clone(), "Bob".into()).unwrap();
    let joined = create_user(d.clone(), " Bob ".into()).unwrap();
    assert_eq!(joined.slug, "Bob");
    assert_eq!(list_users(d).unwrap().len(), 1);
}

#[test]
fn create_with_blank_name_is_an_error() {
    let (_, d) = dav();
    let err = create_user(d, "   ".into()).unwrap_err();
    assert!(err.to_string().contains("must not be empty"), "{err}");
}

#[test]
fn ensure_user_space_creates_the_folder() {
    let (raw, d) = dav();
    ensure_user_space(d, "bob".into()).unwrap();
    assert!(raw.dirs.lock().unwrap().contains("users/bob"));
}

#[test]
fn list_users_on_empty_server_is_empty() {
    let (_, d) = dav();
    assert!(list_users(d).unwrap().is_empty());
}
