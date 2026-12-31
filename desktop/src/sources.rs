//! Source list edits shared by the app and the CLI (`waystone source add|remove|list`).

use crate::config::{SyncTarget, WaystoneConfig, validate_sync_target};
use crate::detect::detect_folder_layout;
use crate::helpers::same_path;
use crate::model::{FolderLayout, TargetInput, adapter_label, target_from_input};
use std::path::{Path, PathBuf};

/// The command that adds a source, for the hints shown while there is none.
pub const ADD_SOURCE_HINT: &str = "`waystone source add --path <folder>`";

#[derive(Debug, PartialEq, Eq)]
pub enum SourceError {
    NotFound(usize),
    Invalid(String),
}

impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotFound(id) => write!(f, "No source #{id}."),
            Self::Invalid(message) => f.write_str(message),
        }
    }
}

impl std::error::Error for SourceError {}

fn refused(message: String) -> SourceError {
    log::info!("[saves] source refused: {message}");
    SourceError::Invalid(message)
}

pub fn target_at(config: &WaystoneConfig, id: usize) -> Result<SyncTarget, SourceError> {
    config
        .targets
        .get(id)
        .cloned()
        .ok_or(SourceError::NotFound(id))
}

/// The config with target `id` replaced by `input`, or `input` added when `id` is None.
pub fn with_upserted_target(
    config: &WaystoneConfig,
    id: Option<usize>,
    input: TargetInput,
) -> Result<WaystoneConfig, SourceError> {
    let existing = id.map(|i| target_at(config, i)).transpose()?;
    let target = target_from_input(input, existing.as_ref());
    validate_sync_target(&target).map_err(|e| SourceError::Invalid(format!("{e:#}")))?;
    let mut next = config.clone();
    match id {
        Some(i) => next.targets[i] = target,
        None => next.targets.push(target),
    }
    Ok(next)
}

/// The config without target `id`.
pub fn without_target(config: &WaystoneConfig, id: usize) -> Result<WaystoneConfig, SourceError> {
    target_at(config, id)?;
    let mut next = config.clone();
    next.targets.remove(id);
    Ok(next)
}

/// `waystone source add`: a folder, and what overrides its detected layout.
#[derive(Debug, Clone, Default)]
pub struct AddSource {
    pub path: PathBuf,
    pub adapter: Option<String>,
    pub system: Option<String>,
    pub name: Option<String>,
    pub preset: Option<String>,
    pub save_dir: Option<PathBuf>,
    /// `lichii` only: the profile synced, by name (any case) or raw id; None = the first one.
    pub profile: Option<String>,
}

/// `path` made absolute against the current folder (symlinks kept, as the app keeps them): the
/// config is read by processes started elsewhere (the app, a `waystone watch` service).
fn absolute(path: &Path) -> Result<PathBuf, SourceError> {
    std::path::absolute(path)
        .map_err(|e| refused(format!("Cannot resolve {}: {e}", path.display())))
}

/// The source `add` describes, with absolute folders: its adapter and system come from the
/// folder's layout (`detect_folder_layout`) unless given.
fn input_for_add(add: &AddSource) -> Result<TargetInput, SourceError> {
    let path = absolute(&add.path)?;
    let save_dir = add.save_dir.as_deref().map(absolute).transpose()?;
    let shown = path.display();
    let (adapter, system) = match detect_folder_layout(&path) {
        FolderLayout::Missing => return Err(refused(format!("No folder at {shown}."))),
        FolderLayout::Unreadable { error } => {
            return Err(refused(format!("Cannot read {shown}: {error}")));
        }
        FolderLayout::Empty => match &add.adapter {
            Some(adapter) => (adapter.clone(), add.system.clone().unwrap_or_default()),
            None => {
                return Err(refused(format!(
                    "{shown} holds no saves Waystone recognizes. Pass --adapter to add it anyway."
                )));
            }
        },
        FolderLayout::Detected {
            adapter: detected,
            systems,
            ..
        } => {
            let adapter = add.adapter.clone().unwrap_or_else(|| detected.clone());
            let system = match &add.system {
                Some(system) => system.clone(),
                None if adapter == detected => match systems.as_slice() {
                    [] => String::new(),
                    [one] => one.clone(),
                    several => {
                        return Err(refused(format!(
                            "Several systems are plausible for {shown}: {}. Pass --system.",
                            several.join(", ")
                        )));
                    }
                },
                None => String::new(),
            };
            (adapter, system)
        }
    };
    log::info!("[saves] source add {shown}: adapter={adapter} system={system:?}");
    let profile = match add.profile.as_deref() {
        None => None,
        Some(_) if adapter != crate::helpers::LICHII_ADAPTER => {
            return Err(refused(format!(
                "--lichii-profile applies to Lichii sources only, not {adapter}."
            )));
        }
        Some(wanted) => Some(lichii_profile_id(&path, wanted)?),
    };
    Ok(TargetInput {
        name: add
            .name
            .clone()
            .unwrap_or_else(|| adapter_label(&adapter).to_string()),
        path: path.display().to_string(),
        adapter,
        system,
        preset: add.preset.clone(),
        save_dir: save_dir.map(|d| d.display().to_string()),
        profile,
    })
}

/// The raw id of the Lichii profile `wanted` names: an id, else a name (case-insensitive).
fn lichii_profile_id(data_dir: &Path, wanted: &str) -> Result<String, SourceError> {
    let profiles =
        crate::helpers::read_lichii_profiles(data_dir).map_err(|e| refused(format!("{e:#}")))?;
    let wanted = wanted.trim();
    let found = profiles
        .iter()
        .find(|p| p.raw_id().eq_ignore_ascii_case(wanted))
        .or_else(|| {
            profiles
                .iter()
                .find(|p| p.username.to_lowercase() == wanted.to_lowercase())
        });
    match found {
        Some(p) => {
            log::info!(
                "[saves] source add: lichii profile '{}' ({})",
                p.username,
                p.raw_id()
            );
            Ok(p.raw_id())
        }
        None => {
            let names: Vec<&str> = profiles.iter().map(|p| p.username.as_str()).collect();
            Err(refused(format!(
                "No Lichii profile \"{wanted}\". Profiles: {}.",
                names.join(", ")
            )))
        }
    }
}

/// The config with the source `add` describes appended, and its id. Refuses a name already
/// taken and the same adapter on the same folder.
pub fn add_source(
    config: &WaystoneConfig,
    add: &AddSource,
) -> Result<(WaystoneConfig, usize), SourceError> {
    let input = input_for_add(add)?;
    let name = input.name.trim();
    if let Some(id) = config.targets.iter().position(|t| t.name.trim() == name) {
        return Err(refused(format!(
            "A source named \"{name}\" exists (#{id}). Pass --name."
        )));
    }
    if let Some((id, t)) = config
        .targets
        .iter()
        .enumerate()
        .find(|(_, t)| t.adapter == input.adapter && same_path(&t.path, Path::new(&input.path)))
    {
        return Err(refused(format!(
            "{} is already source #{id} \"{}\".",
            input.path, t.name
        )));
    }
    let next = with_upserted_target(config, None, input)?;
    let id = next.targets.len() - 1;
    Ok((next, id))
}

/// The id of the source `sel` names: a unique exact name, else an id in range.
pub fn find_source(config: &WaystoneConfig, sel: &str) -> Result<usize, SourceError> {
    let matches: Vec<usize> = config
        .targets
        .iter()
        .enumerate()
        .filter(|(_, t)| t.name.trim() == sel)
        .map(|(i, _)| i)
        .collect();
    match matches.as_slice() {
        [one] => Ok(*one),
        [] => sel
            .parse::<usize>()
            .ok()
            .filter(|id| *id < config.targets.len())
            .ok_or_else(|| {
                refused(format!(
                    "No source named or numbered \"{sel}\". See `waystone source list`."
                ))
            }),
        several => {
            let ids: Vec<String> = several.iter().map(|i| format!("#{i}")).collect();
            Err(refused(format!(
                "Several sources are named {sel}: {}. Remove one by id.",
                ids.join(", ")
            )))
        }
    }
}

/// One line of `waystone source list`.
pub fn source_line(id: usize, t: &SyncTarget) -> String {
    let system = if t.system.is_empty() { "-" } else { &t.system };
    let mut line = format!(
        "#{id}  {}  {}  {system}  {}",
        t.name,
        t.adapter,
        t.path.display()
    );
    if let Some(dir) = &t.save_dir {
        line.push_str(&format!("  saves: {}", dir.display()));
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(name: &str, path: &str) -> TargetInput {
        serde_json::from_value(serde_json::json!({
            "name": name, "path": path, "adapter": "jksv", "system": "switch",
            "preset": null, "saveDir": null
        }))
        .unwrap()
    }

    fn invalid<T: std::fmt::Debug>(r: Result<T, SourceError>) -> String {
        match r.unwrap_err() {
            SourceError::Invalid(m) => m,
            other => panic!("expected Invalid, got {other:?}"),
        }
    }

    #[test]
    fn adding_a_source_at_a_configured_folder_keeps_what_the_form_sent() {
        let config = WaystoneConfig {
            targets: vec![SyncTarget::plain("Old", Path::new("/j"), "jksv", "switch")],
            ..Default::default()
        };
        let next = with_upserted_target(&config, None, input("New", "/j")).unwrap();
        let names: Vec<&str> = next.targets.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Old", "New"]);
    }

    #[test]
    fn editing_replaces_the_target_in_place_and_rejects_unknown_ids() {
        let config = WaystoneConfig {
            targets: vec![
                SyncTarget::plain("A", Path::new("/a"), "jksv", "switch"),
                SyncTarget::plain("B", Path::new("/b"), "jksv", "switch"),
            ],
            ..Default::default()
        };
        let next = with_upserted_target(&config, Some(1), input("B2", "/b2")).unwrap();
        assert_eq!(next.targets[1].name, "B2");
        assert_eq!(next.targets[1].path, Path::new("/b2"));
        assert_eq!(
            with_upserted_target(&config, Some(2), input("C", "/c")).unwrap_err(),
            SourceError::NotFound(2)
        );
        assert!(matches!(
            with_upserted_target(&config, None, input(" ", "/c")).unwrap_err(),
            SourceError::Invalid(_)
        ));
    }

    #[test]
    fn removing_a_target_shifts_the_later_ones() {
        let config = WaystoneConfig {
            targets: vec![
                SyncTarget::plain("A", Path::new("/a"), "jksv", "switch"),
                SyncTarget::plain("B", Path::new("/b"), "jksv", "switch"),
            ],
            ..Default::default()
        };
        let next = without_target(&config, 0).unwrap();
        assert_eq!(next.targets.len(), 1);
        assert_eq!(next.targets[0].name, "B");
        assert_eq!(
            without_target(&config, 2).unwrap_err(),
            SourceError::NotFound(2)
        );
    }

    #[test]
    fn missing_target_id_is_not_found() {
        let config = WaystoneConfig::default();
        let err = target_at(&config, 0).unwrap_err();
        assert_eq!(err, SourceError::NotFound(0));
        assert_eq!(err.to_string(), "No source #0.");
    }

    fn add(path: &Path) -> AddSource {
        AddSource {
            path: path.to_path_buf(),
            adapter: None,
            system: None,
            name: None,
            preset: None,
            save_dir: None,
            profile: None,
        }
    }

    fn lichii_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let save = dir
            .path()
            .join("nand/user/save/0000000000000000/1/0100000000010000");
        std::fs::create_dir_all(&save).unwrap();
        std::fs::write(save.join("main"), b"save").unwrap();
        dir
    }

    fn mgba_dir() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Pokemon Emerald.sav"), b"save").unwrap();
        dir
    }

    #[test]
    fn a_lichii_folder_is_detected_with_its_fixed_system_and_label() {
        let dir = lichii_dir();
        let input = input_for_add(&add(dir.path())).unwrap();
        assert_eq!(input.adapter, "lichii");
        assert_eq!(input.system, "switch");
        assert_eq!(input.name, adapter_label("lichii"));
        assert_eq!(input.path, dir.path().display().to_string());
    }

    fn lichii_dir_with_profiles() -> tempfile::TempDir {
        let dir = lichii_dir();
        let dat = dir
            .path()
            .join(waystone_core::adapters::lichii::PROFILES_PATH);
        std::fs::create_dir_all(dat.parent().unwrap()).unwrap();
        std::fs::write(
            &dat,
            crate::helpers::tests::profiles_dat(&[([0x11; 16], "Kevin"), ([0x42; 16], "Guest")]),
        )
        .unwrap();
        dir
    }

    fn with_profile(path: &Path, profile: &str) -> AddSource {
        AddSource {
            profile: Some(profile.into()),
            ..add(path)
        }
    }

    #[test]
    fn a_lichii_profile_is_picked_by_name_case_insensitively_or_by_id() {
        let dir = lichii_dir_with_profiles();
        let guest = "42".repeat(16);
        let by_name = input_for_add(&with_profile(dir.path(), "guest")).unwrap();
        assert_eq!(by_name.profile.as_deref(), Some(guest.as_str()));
        let by_id = input_for_add(&with_profile(dir.path(), &guest)).unwrap();
        assert_eq!(by_id.profile.as_deref(), Some(guest.as_str()));
        assert_eq!(input_for_add(&add(dir.path())).unwrap().profile, None);
    }

    #[test]
    fn an_unknown_lichii_profile_lists_the_profiles() {
        let dir = lichii_dir_with_profiles();
        let msg = invalid(input_for_add(&with_profile(dir.path(), "nobody")));
        assert!(msg.contains("No Lichii profile \"nobody\""), "{msg}");
        assert!(msg.contains("Kevin, Guest"), "{msg}");
    }

    #[test]
    fn a_lichii_profile_on_another_adapter_is_refused() {
        let dir = mgba_dir();
        let gba = AddSource {
            system: Some("gba".into()),
            ..with_profile(dir.path(), "Kevin")
        };
        let msg = invalid(input_for_add(&gba));
        assert!(msg.contains("--lichii-profile"), "{msg}");
    }

    #[test]
    fn relative_folders_are_stored_absolute() {
        let forced = AddSource {
            path: PathBuf::from("."),
            adapter: Some("mgba".into()),
            system: Some("gba".into()),
            save_dir: Some(PathBuf::from("saves")),
            ..Default::default()
        };
        let input = input_for_add(&forced).unwrap();
        let cwd = std::env::current_dir().unwrap();
        assert_eq!(input.path, cwd.display().to_string());
        assert_eq!(
            input.save_dir,
            Some(cwd.join("saves").display().to_string())
        );
    }

    #[test]
    fn a_missing_folder_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("gone");
        let msg = invalid(input_for_add(&add(&gone)));
        assert_eq!(msg, format!("No folder at {}.", gone.display()));
    }

    #[test]
    fn an_empty_folder_needs_an_explicit_adapter() {
        let dir = tempfile::tempdir().unwrap();
        let msg = invalid(input_for_add(&add(dir.path())));
        assert!(msg.contains("Pass --adapter"), "{msg}");
        let forced = AddSource {
            adapter: Some("mgba".into()),
            system: Some("gba".into()),
            ..add(dir.path())
        };
        let input = input_for_add(&forced).unwrap();
        assert_eq!(
            (input.adapter.as_str(), input.system.as_str()),
            ("mgba", "gba")
        );
        assert_eq!(input.name, "mGBA");
    }

    #[test]
    fn several_plausible_systems_need_an_explicit_system() {
        let dir = mgba_dir();
        let msg = invalid(input_for_add(&add(dir.path())));
        assert_eq!(
            msg,
            format!(
                "Several systems are plausible for {}: gba, gbc, gb. Pass --system.",
                dir.path().display()
            )
        );
        let picked = AddSource {
            system: Some("gbc".into()),
            name: Some("Handheld".into()),
            ..add(dir.path())
        };
        let input = input_for_add(&picked).unwrap();
        assert_eq!(
            (
                input.adapter.as_str(),
                input.system.as_str(),
                input.name.as_str()
            ),
            ("mgba", "gbc", "Handheld")
        );
    }

    #[test]
    fn add_source_appends_and_returns_the_new_id() {
        let dir = lichii_dir();
        let config = WaystoneConfig {
            targets: vec![SyncTarget::plain("A", Path::new("/a"), "jksv", "switch")],
            ..Default::default()
        };
        let (next, id) = add_source(&config, &add(dir.path())).unwrap();
        assert_eq!(id, 1);
        assert_eq!(next.targets[1].adapter, "lichii");
        assert_eq!(next.targets[1].system, "switch");
    }

    #[test]
    fn add_source_refuses_a_duplicate_name_or_the_same_adapter_on_the_same_folder() {
        let dir = lichii_dir();
        let config = WaystoneConfig {
            targets: vec![SyncTarget::plain(
                " Lichii ",
                Path::new("/elsewhere"),
                "jksv",
                "switch",
            )],
            ..Default::default()
        };
        let named = AddSource {
            name: Some("Lichii".into()),
            ..add(dir.path())
        };
        assert_eq!(
            invalid(add_source(&config, &named)),
            "A source named \"Lichii\" exists (#0). Pass --name."
        );

        let (config, _) = add_source(&config, &add(dir.path())).unwrap();
        let again = AddSource {
            name: Some("Other".into()),
            ..add(dir.path())
        };
        assert_eq!(
            invalid(add_source(&config, &again)),
            format!(
                "{} is already source #1 \"{}\".",
                dir.path().display(),
                adapter_label("lichii")
            )
        );
    }

    fn named(names: &[&str]) -> WaystoneConfig {
        WaystoneConfig {
            targets: names
                .iter()
                .map(|n| SyncTarget::plain(n, Path::new("/x"), "jksv", "switch"))
                .collect(),
            ..Default::default()
        }
    }

    #[test]
    fn find_source_by_name_then_by_id() {
        let config = named(&["Lichii", "2", "Retro"]);
        assert_eq!(find_source(&config, "Retro"), Ok(2));
        assert_eq!(find_source(&config, "2"), Ok(1), "a name wins over an id");
        assert_eq!(find_source(&config, "0"), Ok(0));
    }

    #[test]
    fn find_source_refuses_ambiguous_and_unknown() {
        let config = named(&["A", "X", "B", "X"]);
        assert_eq!(
            invalid(find_source(&config, "X")),
            "Several sources are named X: #1, #3. Remove one by id."
        );
        assert_eq!(
            invalid(find_source(&config, "7")),
            "No source named or numbered \"7\". See `waystone source list`."
        );
        assert!(find_source(&config, "nope").is_err());
    }

    #[test]
    fn source_line_shows_id_name_adapter_system_and_folder() {
        let mut t = SyncTarget::plain("Lichii", Path::new("/srv/lichii"), "lichii", "switch");
        assert_eq!(
            source_line(0, &t),
            "#0  Lichii  lichii  switch  /srv/lichii"
        );
        t.system = String::new();
        t.save_dir = Some(PathBuf::from("/srv/saves"));
        assert_eq!(
            source_line(3, &t),
            "#3  Lichii  lichii  -  /srv/lichii  saves: /srv/saves"
        );
    }
}
