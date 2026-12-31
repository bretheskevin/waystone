use crate::config::SyncTarget;
use crate::helpers;
use crate::save_io::DesktopSaveIo;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use waystone_core::adapters::lichii_games;
use waystone_core::conflict::{ConflictPolicy, ConflictWinner, SyncDecision};
use waystone_core::crypto::Vault;
use waystone_core::model::{NormalizedSave, SystemId};
use waystone_sync::WebDav;
use waystone_sync::engine::{
    self, MAX_ERROR_MESSAGES, PlanEntry, SyncPhase, SyncProgressSink, SyncSummary,
};
use waystone_sync::remote_only::{RomRef, TitleRef, remote_only_saves, remote_only_titles};
use waystone_sync::title_index::fetch_title_index;

pub fn phase_label(phase: SyncPhase) -> &'static str {
    match phase {
        SyncPhase::Pushing => "Uploading",
        SyncPhase::Pulling => "Downloading",
        SyncPhase::Restoring => "Restoring",
    }
}

pub struct NoProgress;

impl SyncProgressSink for NoProgress {
    fn started(&self, _: usize) {}
    fn item(&self, _: usize, _: usize, _: &NormalizedSave, _: SyncPhase) {}
    fn is_cancelled(&self) -> bool {
        false
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Selection {
    All,
    Target(usize),
    Save { target: usize, group_key: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RunMode {
    Sync,
    Push,
    Pull,
    /// Automatic push: plans like `Sync` (policy-respecting) but never pulls.
    AutoPush,
}

/// Remote-only ROM slots can only be pulled, so neither a forced nor an automatic push probes
/// for them.
fn wants_remote_only(mode: RunMode) -> bool {
    !matches!(mode, RunMode::Push | RunMode::AutoPush)
}

#[derive(Debug, Default)]
pub struct Collected {
    /// (target index, save)
    pub saves: Vec<(usize, NormalizedSave)>,
    pub scan_errors: Vec<String>,
}

pub struct PlannedRun {
    pub entries: Vec<PlanEntry>,
    /// plan index -> target index
    pub owners: Vec<usize>,
    pub scan_errors: Vec<String>,
}

fn selected_targets(sel: &Selection, count: usize) -> Vec<usize> {
    match sel {
        Selection::All => (0..count).collect(),
        Selection::Target(i) | Selection::Save { target: i, .. } => vec![*i],
    }
}

fn remote_only_for(
    target: &SyncTarget,
    local: &[NormalizedSave],
    vault: &Vault,
    dav: &dyn WebDav,
) -> Vec<NormalizedSave> {
    let roms = match helpers::scan_target_roms(target) {
        Ok(r) => r,
        Err(e) => {
            log::warn!("[sync] remote-only scan {} failed: {e:#}", target.name);
            return Vec::new();
        }
    };
    let refs: Vec<RomRef> = roms
        .into_iter()
        .map(|r| RomRef {
            system: r.system,
            rom_id: r.rom_id,
            display_name: r.display_name,
        })
        .collect();
    let keys: BTreeSet<String> = local.iter().map(|s| s.group_key.clone()).collect();
    remote_only_saves(vault, &refs, &keys, dav)
}

fn remote_only_lichii(
    target: &SyncTarget,
    local: &[NormalizedSave],
    titles: &BTreeMap<String, String>,
    vault: &Vault,
    dav: &dyn WebDav,
) -> Vec<NormalizedSave> {
    let Some(installed) = helpers::lichii_installed_games(target) else {
        log::warn!(
            "[titles] {}: Lichii's game list is unknown, so no server-only save is listed or pulled",
            target.name
        );
        return Vec::new();
    };
    let refs = installed_title_refs(titles, &installed);
    let keys: BTreeSet<String> = local.iter().map(|s| s.group_key.clone()).collect();
    log::info!(
        "[titles] {}: probing {} of {} mapped title(s) for remote-only saves (the others are not in Lichii's game list)",
        target.name,
        refs.len(),
        titles.len()
    );
    remote_only_titles(vault, &refs, &keys, dav)
}

/// The mapped titles that are games in Lichii's game list. Only those get server-only slots, so
/// neither the library nor a sync brings in a save for a game that is not on this PC.
fn installed_title_refs(
    titles: &BTreeMap<String, String>,
    installed: &BTreeSet<u64>,
) -> Vec<TitleRef> {
    titles
        .iter()
        .filter(|(title_id, _)| lichii_games::is_installed(installed, title_id))
        .map(|(title_id, display_name)| TitleRef {
            title_id: title_id.clone(),
            display_name: display_name.clone(),
        })
        .collect()
}

fn lichii_selected(targets: &[SyncTarget], sel: &Selection) -> bool {
    selected_targets(sel, targets.len()).into_iter().any(|i| {
        targets
            .get(i)
            .is_some_and(|t| helpers::is_lichii(&t.adapter))
    })
}

/// `collect_saves` for a run with a session: refreshes the Switch title cache first when a
/// selected target is `lichii`, and probes remote-only slots unless `mode` is a forced push.
pub fn collect_saves_online(
    targets: &[SyncTarget],
    sel: &Selection,
    mode: RunMode,
    vault: &Vault,
    dav: &dyn WebDav,
) -> Result<Collected> {
    if lichii_selected(targets, sel)
        && let Some(cache) = helpers::title_cache_path()
    {
        refresh_title_index_at(vault, dav, &cache);
    }
    let remote = wants_remote_only(mode).then_some((vault, dav));
    collect_saves(targets, sel, remote)
}

/// Local saves (+ remote-only ROM / lichii title slots when `remote` is given) per selected target.
pub fn collect_saves(
    targets: &[SyncTarget],
    sel: &Selection,
    remote: Option<(&Vault, &dyn WebDav)>,
) -> Result<Collected> {
    let title_cache = if lichii_selected(targets, sel) {
        helpers::cached_titles()
    } else {
        BTreeMap::new()
    };
    collect_saves_with(targets, sel, remote, &title_cache)
}

/// `collect_saves` with the Switch title cache given (read once per run, not per target).
pub fn collect_saves_with(
    targets: &[SyncTarget],
    sel: &Selection,
    remote: Option<(&Vault, &dyn WebDav)>,
    title_cache: &BTreeMap<String, String>,
) -> Result<Collected> {
    let mut out = Collected::default();
    for idx in selected_targets(sel, targets.len()) {
        let target = targets
            .get(idx)
            .ok_or_else(|| anyhow::anyhow!("no target at index {idx}"))?;
        let lichii_titles = helpers::is_lichii(&target.adapter)
            .then(|| helpers::lichii_titles(target, title_cache));
        let loaded = match &lichii_titles {
            Some(titles) => helpers::load_lichii_saves(target, titles),
            None => helpers::load_target_saves(target),
        };
        let mut saves = match loaded {
            Ok(s) => s,
            Err(e) if matches!(sel, Selection::Save { .. }) => return Err(e),
            Err(e) => {
                log::warn!("[sync] target {} scan failed: {e:#}", target.name);
                out.scan_errors.push(format!("{}: {e:#}", target.name));
                continue;
            }
        };
        if let Some((vault, dav)) = remote {
            let extra = match &lichii_titles {
                Some(titles) => remote_only_lichii(target, &saves, titles, vault, dav),
                None if helpers::is_rom_keyed(&target.adapter) => {
                    remote_only_for(target, &saves, vault, dav)
                }
                None => Vec::new(),
            };
            saves.extend(extra);
        }
        if let Selection::Save { group_key, .. } = sel {
            saves.retain(|s| &s.group_key == group_key);
        }
        log::info!(
            "[sync] target {}: {} save(s) collected",
            target.name,
            saves.len()
        );
        out.saves.extend(saves.into_iter().map(|s| (idx, s)));
    }
    Ok(out)
}

pub fn plan_run(
    vault: &Vault,
    collected: Collected,
    device_id: &str,
    policy: ConflictPolicy,
    mode: RunMode,
    dav: &dyn WebDav,
) -> PlannedRun {
    let Collected { saves, scan_errors } = collected;
    let (owners, saves): (Vec<usize>, Vec<NormalizedSave>) = saves.into_iter().unzip();
    let (owners, entries) = match mode {
        RunMode::Sync => (owners, engine::plan(vault, &saves, device_id, policy, dav)),
        RunMode::Push => {
            let mut o = Vec::new();
            let mut e = Vec::new();
            for (owner, save) in owners.into_iter().zip(saves) {
                if let Some(entry) = engine::forced_push(save) {
                    o.push(owner);
                    e.push(entry);
                }
            }
            (o, e)
        }
        RunMode::Pull => {
            let (o, e): (Vec<usize>, Vec<PlanEntry>) = owners
                .into_iter()
                .zip(engine::plan(vault, &saves, device_id, policy, dav))
                .filter(|(_, e)| e.action == engine::PlanAction::Pull)
                .unzip();
            (o, e)
        }
        RunMode::AutoPush => {
            auto_push_entries(owners, engine::plan(vault, &saves, device_id, policy, dav))
        }
    };
    PlannedRun {
        entries,
        owners,
        scan_errors,
    }
}

/// Keeps what an automatic push may do: a running emulator could write its in-memory save over
/// a pulled one, so pulls are dropped (left for a manual sync), and a conflict the server won
/// under the policy is kept as an unresolved conflict (counted, skipped by `engine::execute`).
fn auto_push_entries(owners: Vec<usize>, entries: Vec<PlanEntry>) -> (Vec<usize>, Vec<PlanEntry>) {
    let total = entries.len();
    let (owners, entries): (Vec<usize>, Vec<PlanEntry>) = owners
        .into_iter()
        .zip(entries)
        .filter_map(|(owner, mut e)| {
            if e.action != engine::PlanAction::Pull {
                return Some((owner, e));
            }
            if matches!(
                e.decision,
                Some(SyncDecision::ConflictResolved {
                    winner: ConflictWinner::Remote,
                    ..
                })
            ) {
                log::info!(
                    "[sync] {}: server save is newer -- not pulled automatically",
                    e.save.group_key
                );
                e.action = engine::PlanAction::Conflict;
                Some((owner, e))
            } else {
                log::info!(
                    "[sync] {}: server has a newer save -- left for a manual sync",
                    e.save.group_key
                );
                None
            }
        })
        .unzip();
    log::info!(
        "[sync] auto-push plan: kept {} of {total} ({})",
        entries.len(),
        engine::describe(&entries)
    );
    (owners, entries)
}

/// Merges the Switch title index into the `cache` file (server names win); a failed or empty
/// fetch keeps it. Cached names the server dropped stay: a game deleted from the console after
/// its save moved to Lichii keeps its name.
fn refresh_title_index_at(vault: &Vault, dav: &dyn WebDav, cache: &Path) {
    log::info!("[titles] refreshing title index -> {}", cache.display());
    let fetched = match fetch_title_index(vault, dav, SystemId::Switch) {
        Ok(t) => t,
        Err(e) => {
            log::warn!("[titles] title index fetch failed: {e}; keeping the cached one");
            return;
        }
    };
    if fetched.is_empty() {
        log::info!("[titles] server has no title names; keeping the cached index");
        return;
    }
    let from_server = fetched.len();
    let mut titles = helpers::read_title_cache(cache);
    titles.extend(fetched);
    let write = || -> Result<()> {
        if let Some(dir) = cache.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = cache.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&titles)?)?;
        std::fs::rename(&tmp, cache)?;
        Ok(())
    };
    match write() {
        Ok(()) => log::info!(
            "[titles] cached {} title(s) ({from_server} from the server) at {}",
            titles.len(),
            cache.display()
        ),
        Err(e) => log::warn!(
            "[titles] write title cache {} failed: {e:#}",
            cache.display()
        ),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn execute_run(
    vault: &Vault,
    run: &PlannedRun,
    targets: &[SyncTarget],
    device_id: &str,
    safety_backup: bool,
    backups_root: PathBuf,
    dav: &dyn WebDav,
    progress: &dyn SyncProgressSink,
) -> SyncSummary {
    let io = DesktopSaveIo {
        targets,
        owners: &run.owners,
        safety_backup,
        backups_root,
    };
    let mut summary = engine::execute(vault, &run.entries, device_id, dav, &io, progress);
    for e in &run.scan_errors {
        summary.errors += 1;
        if summary.error_messages.len() < MAX_ERROR_MESSAGES {
            summary.error_messages.push(e.clone());
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use waystone_sync::testing::MemoryDav;

    fn vault() -> Vault {
        Vault::init("sync-run-tests").unwrap().0
    }

    fn target(dir: &Path) -> SyncTarget {
        SyncTarget::plain("GBA", dir, "mgba", "gba")
    }

    fn run(
        v: &Vault,
        dav: &MemoryDav,
        device: &str,
        targets: &[SyncTarget],
        sel: Selection,
        mode: RunMode,
    ) -> (PlannedRun, SyncSummary) {
        let collected = collect_saves(targets, &sel, None).unwrap();
        let planned = plan_run(v, collected, device, ConflictPolicy::NewestWins, mode, dav);
        let backups = tempfile::tempdir().unwrap();
        let summary = execute_run(
            v,
            &planned,
            targets,
            device,
            true,
            backups.path().to_path_buf(),
            dav,
            &NoProgress,
        );
        (planned, summary)
    }

    #[test]
    fn sync_pushes_a_fresh_local_save() {
        let (v, dav) = (vault(), MemoryDav::new());
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Game.sav"), b"v1").unwrap();
        let (planned, s) = run(
            &v,
            &dav,
            "dev-a",
            &[target(dir.path())],
            Selection::All,
            RunMode::Sync,
        );
        assert_eq!(planned.entries.len(), 1);
        assert_eq!((s.pushed, s.errors), (1, 0), "{s:?}");
        assert!(dav.keys().iter().any(|k| k.ends_with("heads/dev-a.json")));
    }

    #[test]
    fn pull_restores_newer_remote_and_writes_own_head() {
        let (v, dav) = (vault(), MemoryDav::new());
        let (a, b) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for d in [&a, &b] {
            std::fs::write(d.path().join("Game.sav"), b"v1").unwrap();
        }
        run(
            &v,
            &dav,
            "dev-a",
            &[target(a.path())],
            Selection::All,
            RunMode::Sync,
        );
        run(
            &v,
            &dav,
            "dev-b",
            &[target(b.path())],
            Selection::All,
            RunMode::Push,
        );
        std::fs::write(a.path().join("Game.sav"), b"v2-newer").unwrap();
        let mut newer = helpers::load_target_saves(&target(a.path())).unwrap();
        newer[0].mtime = "2030-01-01T00:00:00Z".into();
        waystone_sync::push_one(&v, &newer[0], "dev-a", &dav).unwrap();

        let (planned, s) = run(
            &v,
            &dav,
            "dev-b",
            &[target(b.path())],
            Selection::All,
            RunMode::Pull,
        );
        assert_eq!(planned.entries.len(), 1);
        assert_eq!((s.pulled, s.errors), (1, 0), "{s:?}");
        assert_eq!(
            std::fs::read(b.path().join("Game.sav")).unwrap(),
            b"v2-newer"
        );
        let heads = waystone_sync::read_remote_heads(&v, &newer[0], &dav).unwrap();
        let head = |d: &str| {
            heads
                .iter()
                .find(|h| h.device_id == d)
                .unwrap()
                .hash
                .clone()
        };
        assert_eq!(head("dev-b"), head("dev-a"));
    }

    #[test]
    fn push_skips_remote_only_saves() {
        let v = vault();
        let remote_only = NormalizedSave {
            files: Vec::new(),
            ..sample_save("gba/ABCD/battery")
        };
        let collected = Collected {
            saves: vec![(0, remote_only)],
            scan_errors: vec![],
        };
        let planned = plan_run(
            &v,
            collected,
            "dev",
            ConflictPolicy::NewestWins,
            RunMode::Push,
            &MemoryDav::new(),
        );
        assert!(planned.entries.is_empty() && planned.owners.is_empty());
    }

    fn sample_save(group_key: &str) -> NormalizedSave {
        use waystone_core::model::*;
        NormalizedSave {
            id: SaveId {
                source: "mgba".into(),
                system: SystemId::Gba,
                game: GameRef {
                    key: "ABCD".into(),
                    display_name: "g".into(),
                    confidence: Confidence::Strong,
                    title_id: None,
                    serial: None,
                    rom_crc: None,
                },
                slot: "battery".into(),
                kind: SaveKind::Battery,
            },
            group_key: group_key.into(),
            portable: true,
            mtime: String::new(),
            files: vec![("battery".into(), b"x".to_vec())],
        }
    }

    fn plan_entry(group_key: &str, action: engine::PlanAction) -> PlanEntry {
        let mut e = engine::forced_push(sample_save(group_key)).unwrap();
        e.action = action;
        e
    }

    #[test]
    fn auto_push_keeps_safe_actions_and_never_pulls() {
        use engine::PlanAction::*;
        let mut plain_pull = plan_entry("pull", Pull);
        plain_pull.decision = Some(SyncDecision::Pull {
            head_hash: "h".into(),
        });
        let mut remote_won = plan_entry("remote-won", Pull);
        remote_won.decision = Some(SyncDecision::ConflictResolved {
            winner: ConflictWinner::Remote,
            loser_hash: "l".into(),
        });
        let entries = vec![
            plan_entry("push", Push),
            plan_entry("conflict", Conflict),
            plain_pull,
            remote_won,
            plan_entry("insync", InSync),
            plan_entry("error", Error),
        ];
        let (owners, kept) = auto_push_entries(vec![0, 1, 2, 3, 4, 5], entries);
        let actions: Vec<_> = kept.iter().map(|e| e.action).collect();
        assert_eq!(actions, vec![Push, Conflict, Conflict, InSync, Error]);
        assert_eq!(owners, vec![0, 1, 3, 4, 5]);
        assert_eq!(kept[2].save.group_key, "remote-won");
    }

    #[test]
    fn auto_push_does_not_probe_server_only_slots() {
        assert!(!wants_remote_only(RunMode::AutoPush));
    }

    #[test]
    fn selection_save_limits_plan_to_one_entry() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("A.sav"), b"a").unwrap();
        std::fs::write(dir.path().join("B.sav"), b"b").unwrap();
        let targets = [target(dir.path())];
        let all = collect_saves(&targets, &Selection::All, None).unwrap();
        assert_eq!(all.saves.len(), 2);
        let key = all.saves[0].1.group_key.clone();
        let one = collect_saves(
            &targets,
            &Selection::Save {
                target: 0,
                group_key: key.clone(),
            },
            None,
        )
        .unwrap();
        assert_eq!(one.saves.len(), 1);
        assert_eq!(one.saves[0].1.group_key, key);
    }

    #[test]
    fn scan_failure_is_collected_for_all_but_fatal_for_save() {
        let bad = SyncTarget::plain("bad", Path::new("/nonexistent"), "bogus", "gba");
        let targets = [bad];
        let c = collect_saves(&targets, &Selection::All, None).unwrap();
        assert_eq!(c.scan_errors.len(), 1);
        assert!(c.scan_errors[0].starts_with("bad: "));
        let sel = Selection::Save {
            target: 0,
            group_key: "x".into(),
        };
        assert!(collect_saves(&targets, &sel, None).is_err());

        let planned = plan_run(
            &vault(),
            c,
            "dev",
            ConflictPolicy::NewestWins,
            RunMode::Sync,
            &MemoryDav::new(),
        );
        let s = execute_run(
            &vault(),
            &planned,
            &targets,
            "dev",
            false,
            PathBuf::new(),
            &MemoryDav::new(),
            &NoProgress,
        );
        assert_eq!(s.errors, 1);
        assert_eq!(s.error_messages.len(), 1);
    }

    fn decide(local_secs: u64, remote_mtime: &str) -> engine::PlanAction {
        let (v, dav) = (vault(), MemoryDav::new());
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("Game.sav");
        std::fs::write(&file, b"local").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&file)
            .unwrap()
            .set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(local_secs))
            .unwrap();
        let targets = [target(dir.path())];
        let mut remote = helpers::load_target_saves(&targets[0]).unwrap();
        remote[0].files = vec![("battery".into(), b"remote".to_vec())];
        remote[0].mtime = remote_mtime.into();
        waystone_sync::push_one(&v, &remote[0], "dev-other", &dav).unwrap();
        let collected = collect_saves(&targets, &Selection::All, None).unwrap();
        plan_run(
            &v,
            collected,
            "dev-me",
            ConflictPolicy::NewestWins,
            RunMode::Sync,
            &dav,
        )
        .entries[0]
            .action
    }

    #[test]
    fn newest_wins_uses_local_file_mtime() {
        // local 2023-11-14, remote 2020 -> local newer -> push
        assert_eq!(
            decide(1_700_000_000, "2020-01-01T00:00:00Z"),
            engine::PlanAction::Push
        );
        // local 2023-11-14, remote 2030 -> remote newer -> pull
        assert_eq!(
            decide(1_700_000_000, "2030-01-01T00:00:00Z"),
            engine::PlanAction::Pull
        );
    }

    use crate::helpers::tests::{LICHII_LEGACY, SMO, lichii_data_dir, lichii_target};

    fn console_save(slot: &str, content: &[u8]) -> NormalizedSave {
        use waystone_core::model::*;
        NormalizedSave {
            id: SaveId {
                source: "jksv".into(),
                system: SystemId::Switch,
                game: GameRef {
                    key: "supermarioodyssey".into(),
                    display_name: "Super Mario Odyssey".into(),
                    confidence: Confidence::Strong,
                    title_id: None,
                    serial: None,
                    rom_crc: None,
                },
                slot: slot.into(),
                kind: SaveKind::Native,
            },
            group_key: format!("switch/supermarioodyssey/{slot}"),
            portable: true,
            mtime: "2030-01-01T00:00:00Z".into(),
            files: vec![("progress/save.bin".into(), content.to_vec())],
        }
    }

    #[test]
    fn pull_creates_the_lichii_save_dir_of_a_remote_only_title() {
        let (v, dav) = (vault(), MemoryDav::new());
        waystone_sync::push_one(&v, &console_save("main", b"from-switch"), "switch-1", &dav)
            .unwrap();
        let data = lichii_data_dir();
        install_lichii_games(data.path(), &[SMO]);
        let targets = [lichii_target(data.path())];
        let cache = BTreeMap::from([(SMO.to_string(), "Super Mario Odyssey".to_string())]);

        let collected =
            collect_saves_with(&targets, &Selection::All, Some((&v, &dav)), &cache).unwrap();
        assert_eq!(collected.saves.len(), 1);
        let planned = plan_run(
            &v,
            collected,
            "lichii-host",
            ConflictPolicy::NewestWins,
            RunMode::Pull,
            &dav,
        );
        let backups = tempfile::tempdir().unwrap();
        let s = execute_run(
            &v,
            &planned,
            &targets,
            "lichii-host",
            true,
            backups.path().to_path_buf(),
            &dav,
            &NoProgress,
        );
        assert_eq!((s.pulled, s.errors), (1, 0), "{s:?}");
        let written = data.path().join(helpers::LICHII_SAVE_ROOT).join(format!(
            "0000000000000000/{LICHII_LEGACY}/{SMO}/progress/save.bin"
        ));
        assert_eq!(std::fs::read(written).unwrap(), b"from-switch");
        let again = collect_saves_with(&targets, &Selection::All, None, &cache).unwrap();
        assert_eq!(again.saves[0].1.group_key, "switch/supermarioodyssey/main");
    }

    /// Writes Lichii's game-list cache into `data` with the titles `ids` (16-hex title ids).
    fn install_lichii_games(data: &Path, ids: &[&str]) {
        let ids: Vec<u64> = ids
            .iter()
            .map(|t| u64::from_str_radix(t, 16).unwrap())
            .collect();
        crate::helpers::tests::write_lichii_game_list(data, &ids);
    }

    #[test]
    fn a_server_save_of_a_game_lichii_does_not_have_is_neither_listed_nor_pulled() {
        let (v, dav) = (vault(), MemoryDav::new());
        waystone_sync::push_one(&v, &console_save("main", b"from-switch"), "switch-1", &dav)
            .unwrap();
        let data = lichii_data_dir();
        let targets = [lichii_target(data.path())];
        let cache = BTreeMap::from([(SMO.to_string(), "Super Mario Odyssey".to_string())]);
        let collect =
            || collect_saves_with(&targets, &Selection::All, Some((&v, &dav)), &cache).unwrap();

        assert!(
            collect().saves.is_empty(),
            "no game list: nothing from the server"
        );
        install_lichii_games(data.path(), &["0100000000020000"]);
        assert!(collect().saves.is_empty(), "another game installed");
        install_lichii_games(data.path(), &["0100000000020000", SMO]);
        assert_eq!(
            collect().saves.len(),
            1,
            "installed: its server save is listed"
        );
    }

    #[test]
    fn only_titles_in_the_game_list_get_server_only_slots() {
        let titles = BTreeMap::from([
            ("0100000000010000".to_string(), "Hollow Knight".to_string()),
            ("010000000000C000".to_string(), "Celeste".to_string()),
        ]);
        let refs = installed_title_refs(&titles, &BTreeSet::from([0x0100_0000_0000_C000]));
        let names: Vec<&str> = refs.iter().map(|r| r.display_name.as_str()).collect();
        assert_eq!(names, ["Celeste"]);
    }

    struct DownDav;

    impl WebDav for DownDav {
        fn get(&self, _: &str) -> waystone_sync::Result<Option<Vec<u8>>> {
            Err(waystone_sync::SyncError::WebDav("down".into()))
        }
        fn put(&self, _: &str, _: Vec<u8>) -> waystone_sync::Result<()> {
            Err(waystone_sync::SyncError::WebDav("down".into()))
        }
        fn exists(&self, _: &str) -> waystone_sync::Result<bool> {
            Err(waystone_sync::SyncError::WebDav("down".into()))
        }
        fn propfind(&self, _: &str) -> waystone_sync::Result<Vec<String>> {
            Err(waystone_sync::SyncError::WebDav("down".into()))
        }
        fn mkdir_p(&self, _: &str) -> waystone_sync::Result<()> {
            Err(waystone_sync::SyncError::WebDav("down".into()))
        }
    }

    fn publish_titles(v: &Vault, dav: &MemoryDav, titles: &BTreeMap<String, String>) {
        let body = waystone_core::title_index::encode(v, "switch-1", titles.clone()).unwrap();
        let path = waystone_core::title_index::index_path(v, SystemId::Switch, "switch-1");
        dav.put(&path, body).unwrap();
    }

    #[test]
    fn refresh_title_index_writes_the_cache_and_keeps_it_when_offline() {
        let (v, dav) = (vault(), MemoryDav::new());
        let titles = BTreeMap::from([(SMO.to_string(), "Super Mario Odyssey".to_string())]);
        publish_titles(&v, &dav, &titles);
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("titles").join("switch.json");

        refresh_title_index_at(&v, &dav, &cache);
        assert_eq!(helpers::read_title_cache(&cache), titles);

        refresh_title_index_at(&v, &DownDav, &cache);
        assert_eq!(helpers::read_title_cache(&cache), titles);
    }

    #[test]
    fn refresh_title_index_keeps_names_the_server_dropped_and_takes_its_renames() {
        let (v, dav) = (vault(), MemoryDav::new());
        let dir = tempfile::tempdir().unwrap();
        let cache = dir.path().join("titles").join("switch.json");
        const DELETED: &str = "0100000000099000";
        publish_titles(
            &v,
            &dav,
            &BTreeMap::from([
                (SMO.to_string(), "Old Name".to_string()),
                (DELETED.to_string(), "Deleted Game".to_string()),
            ]),
        );
        refresh_title_index_at(&v, &dav, &cache);

        publish_titles(
            &v,
            &dav,
            &BTreeMap::from([(SMO.to_string(), "Super Mario Odyssey".to_string())]),
        );
        refresh_title_index_at(&v, &dav, &cache);

        assert_eq!(
            helpers::read_title_cache(&cache),
            BTreeMap::from([
                (SMO.to_string(), "Super Mario Odyssey".to_string()),
                (DELETED.to_string(), "Deleted Game".to_string()),
            ])
        );
    }
}
