use std::path::PathBuf;

/// `tauri.conf.json` `version` must equal the repo-root `VERSION` (one release number).
fn check_version() -> Result<(), String> {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").map_err(|e| e.to_string())?);
    let conf_path = manifest.join("tauri.conf.json");
    let version_path = manifest.join("../VERSION");
    println!("cargo:rerun-if-changed={}", conf_path.display());
    println!("cargo:rerun-if-changed={}", version_path.display());
    let version = std::fs::read_to_string(&version_path)
        .map_err(|e| format!("repo-root VERSION file is missing ({e})"))?;
    let conf = std::fs::read_to_string(&conf_path)
        .map_err(|e| format!("reading {} failed ({e})", conf_path.display()))?;
    let conf: serde_json::Value =
        serde_json::from_str(&conf).map_err(|e| format!("tauri.conf.json is not JSON ({e})"))?;
    let conf_version = conf["version"].as_str().unwrap_or_default();
    if conf_version != version.trim() {
        return Err(format!(
            "tauri.conf.json version '{conf_version}' differs from VERSION '{}': update both",
            version.trim()
        ));
    }
    Ok(())
}

fn main() {
    if let Err(e) = check_version() {
        panic!("{e}");
    }
    tauri_build::build();
}
