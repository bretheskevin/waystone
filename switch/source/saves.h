#ifndef WAYSTONE_SAVES_H
#define WAYSTONE_SAVES_H

#include <cstdint>
#include <string>
#include <utility>
#include <vector>
#include <switch.h>
#include "net.h"


// Which mounted save a file tree targets: per-user account save ('main' slot) or device save ('device' slot).
enum SwitchSaveKind { SaveAccount, SaveDevice };
static const SwitchSaveKind SWITCH_SAVE_KINDS[] = { SaveAccount, SaveDevice };
inline const char* save_kind_slot(SwitchSaveKind kind) { return kind == SaveDevice ? "device" : "main"; }
inline SwitchSaveKind save_kind_for_slot(const std::string& slot) {
    return slot == save_kind_slot(SaveDevice) ? SaveDevice : SaveAccount;
}

enum TitleSource { SourceInstalled, SourceRom };

struct TitleInfo {
    uint64_t title_id;
    std::string name;      // display name from NACP, or hex TID fallback; ROMs: ROM file stem
    std::string icon_path; // cached icon on sdmc (JPEG/BMP/PNG; empty if none)
    bool has_remote = true; // game dir present on the server; true when unknown (fail-open)
    TitleSource source = SourceInstalled;
    // ROM-only fields (source == SourceRom):
    std::string system;                  // "nds","gba",...,"n64","psx"
    std::string rom_id;                  // core ROM identity (group_key game segment)
    std::string rom_path;                // absolute "sdmc:/..." ROM path
    std::string rom_file_name;           // ROM file name, drives native save names on restore
    std::string flavor = "native";       // save flavor: "native" | "retroarch" (.srm)
    std::string save_dir;                // absolute save dir; restore target when no save exists
    std::vector<std::string> save_paths; // absolute paths of the ROM's existing saves
};

// Installed titles that have a local save for `uid` OR a remote backup. Hidden only when the
// remote PROPFIND succeeded AND the save reader succeeded AND neither exists (fail-open).
// Initializes/exits ns internally. Returns empty vector on failure.
std::vector<TitleInfo> list_titles(const WebDavCfg& dav, AccountUid uid);

// Extract save data for a title+user as a WsFileTree buffer (binary file-tree).
// Paths follow the JKSV convention "<game_name>/main/<relative_file_path>" (account save) and
// "<game_name>/device/<relative_file_path>" (device save, when the title has one) so
// ws_jksv_normalize can parse title_dir=<game_name>, slot="main"|"device".
// Returns an empty vector on failure / no save.
// local_mtime (optional): newest file mtime of the mounted save as ISO-8601 UTC, '' when unusable.
std::vector<uint8_t> extract_save_json(const TitleInfo& title, AccountUid uid,
                                       std::string* local_mtime = nullptr);

// Get the current account UID. Initializes/exits account internally.
// Returns true on success, false on failure.
bool get_active_account(AccountUid* out_uid);

// A console account and its nickname ("" when the profile could not be read).
struct SwitchAccount {
    AccountUid uid;
    std::string nickname;
};

// Every account of the console (accountListAllUsers), with nicknames. Empty on failure (logged).
std::vector<SwitchAccount> list_accounts();

// Nickname of one account (accountGetProfile + accountProfileGet), "" when unavailable.
std::string account_nickname(AccountUid uid);

// Get current UTC time as ISO 8601 string (e.g. "2026-09-02T15:30:00Z").
std::string current_utc_time();

// Get or create a persistent device ID (stored at sdmc:/waystone/device_id.txt).
// Generates a random 32-hex-char ID on first call using randomGet.
// Returns empty string on failure.
std::string get_device_id();

// Restore save files from a WsFileTree buffer (from ws_unzip or
// snapshot_to_file_tree). Paths are save-relative (written under save:/).
// Mounts the account or device save per `kind` (read-write), writes each file, commits with
// fsdevCommitDevice (REQUIRED or writes are lost), then unmounts.
// Returns 0 on success, -1 on decode/mount/write failure.
int write_save_files(u64 title_id, AccountUid uid, SwitchSaveKind kind,
                     const uint8_t* ft_ptr, size_t ft_len);

#endif
