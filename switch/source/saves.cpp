#include "saves.h"
#include "file_tree.h"
#include "sync_rules.h"
#include "remote_set.h"
#include "rom_saves.h"
#include "rom_parse.h"
#include "title_index_publish.h"

#include <algorithm>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <ctime>
#include <map>
#include <set>
#include <dirent.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <switch.h>

// Max icon JPEG size from NsApplicationControlData.
static const size_t ICON_MAX_BYTES = 0x20000;

// Cache icon JPEG to sdmc:/waystone/icons/<TID>.jpg (write once, skip if present).
// Returns the cached file path, or empty string on failure / empty icon.
static std::string cache_icon(uint64_t title_id, const uint8_t* icon, size_t icon_size) {
    if (icon_size < 3) return "";
    // Basic JPEG magic check (SOI: FF D8)
    if (icon[0] != 0xFF || icon[1] != 0xD8) return "";

    const char* dir = "sdmc:/waystone/icons";
    char path[128];
    snprintf(path, sizeof(path), "%s/%016lX.jpg", dir, title_id);

    // Skip write if already cached
    struct stat st;
    if (stat(path, &st) == 0 && st.st_size > 0) return path;

    // Ensure directory exists
    mkdir("sdmc:/waystone", 0755);
    mkdir(dir, 0755);

    FILE* f = fopen(path, "wb");
    if (!f) return "";
    size_t written = fwrite(icon, 1, icon_size, f);
    fclose(f);
    if (written != icon_size) return "";

    printf("[titles] cached icon tid=%016lX -> %s\n", title_id, path);
    return path;
}

static bool collect_local_save_app_ids(AccountUid uid, std::set<u64>& out) {
    out.clear();
    FsSaveDataInfoReader reader;
    Result rc = fsOpenSaveDataInfoReader(&reader, FsSaveDataSpaceId_User);
    if (R_FAILED(rc)) {
        printf("[titles] fsOpenSaveDataInfoReader failed: 0x%X -- local filter disabled (fail-open)\n", rc);
        return false;
    }
    FsSaveDataInfo infos[32];
    size_t scanned = 0, device = 0;
    for (;;) {
        s64 got = 0;
        rc = fsSaveDataInfoReaderRead(&reader, infos, 32, &got);
        if (R_FAILED(rc)) {
            printf("[titles] fsSaveDataInfoReaderRead failed: 0x%X -- local filter disabled\n", rc);
            fsSaveDataInfoReaderClose(&reader);
            return false;
        }
        if (got <= 0) break;
        for (s64 i = 0; i < got; i++) {
            scanned++;
            const u8 type = infos[i].save_data_type;
            if (type == FsSaveDataType_Device) {
                out.insert(infos[i].application_id);
                device++;
                continue;
            }
            if (type != FsSaveDataType_Account) continue;
            if (memcmp(&infos[i].uid, &uid, sizeof(uid)) != 0) continue;
            out.insert(infos[i].application_id);
        }
    }
    fsSaveDataInfoReaderClose(&reader);
    printf("[titles] local saves: %zu title(s) for this user incl. %zu device save(s) (%zu entries scanned)\n",
           out.size(), device, scanned);
    return true;
}

std::vector<TitleInfo> list_titles(const WebDavCfg& dav, AccountUid uid) {
    std::vector<TitleInfo> titles;

    std::set<std::string> remote_games;
    bool filter_active = fetch_remote_game_set(dav, "switch", remote_games);
    std::set<u64> local_ids;
    bool local_ok = collect_local_save_app_ids(uid, local_ids);
    int hidden = 0, via_remote = 0;

    if (R_FAILED(nsInitialize())) {
        printf("nsInitialize failed\n");
        return titles;
    }

    NsApplicationRecord records[256];
    s32 offset = 0;
    int icons_found = 0;
    std::vector<std::pair<std::string, std::string> > index_titles;
    bool records_complete = true;

    while (true) {
        s32 got = 0;
        Result rc = nsListApplicationRecord(records, 256, static_cast<s64>(offset), &got);
        if (R_FAILED(rc)) {
            printf("[titles] nsListApplicationRecord failed at offset %d (rc=0x%X)\n",
                   (int)offset, (unsigned)rc);
            records_complete = false;
            break;
        }
        if (got == 0) break;

        for (s32 i = 0; i < got; i++) {
            TitleInfo info;
            info.title_id = records[i].application_id;

            // Get display name AND icon from NACP control data. ~128 KiB -- heap-allocated.
            NsApplicationControlData* ctrl =
                static_cast<NsApplicationControlData*>(malloc(sizeof(NsApplicationControlData)));
            if (ctrl) {
                u64 actual = 0;
                Result nrc = nsGetApplicationControlData(
                    NsApplicationControlSource_Storage,
                    info.title_id, ctrl, sizeof(NsApplicationControlData), &actual);
                if (R_SUCCEEDED(nrc)) {
                    NacpLanguageEntry* lang = nullptr;
                    nacpGetLanguageEntry(&ctrl->nacp, &lang);
                    if (lang && lang->name[0] != '\0') {
                        info.name = lang->name;
                    }
                    // Icon JPEG follows the NACP in NsApplicationControlData.
                    // actual covers nacp + icon bytes; clamp to declared max.
                    size_t icon_size = 0;
                    if (actual > sizeof(NacpStruct)) {
                        icon_size = actual - sizeof(NacpStruct);
                        if (icon_size > ICON_MAX_BYTES) icon_size = ICON_MAX_BYTES;
                    }
                    info.icon_path = cache_icon(info.title_id, ctrl->icon, icon_size);
                    if (!info.icon_path.empty()) ++icons_found;
                }
                free(ctrl);
            }

            char tid[17];
            snprintf(tid, sizeof(tid), "%016lX", info.title_id);
            // Fallback: uppercase 16-char hex TID
            if (info.name.empty()) info.name = tid;
            index_titles.push_back(std::make_pair(std::string(tid), info.name));

            if (filter_active) info.has_remote = is_in_remote_set(info.name, remote_games);
            bool has_local = !local_ok || local_ids.count(info.title_id) > 0;
            if (filter_active && !info.has_remote && !has_local) {
                printf("[titles] hiding %s (tid=%016lX) -- no local save, no remote backup\n",
                       info.name.c_str(), info.title_id);
                hidden++;
                continue;
            }
            if (filter_active && info.has_remote) via_remote++;

            titles.push_back(info);
        }

        offset += got;
    }

    nsExit();

    if (!records_complete) {
        printf("[titles] application list incomplete (%zu title(s)) -- title index not published\n",
               index_titles.size());
    } else {
        int prc = publish_title_index(dav, "switch", get_device_id(), index_titles);
        if (prc != 0)
            printf("[titles] title index not published (err=%d) -- title list unaffected\n", prc);
    }

    // -- Source 2: RetroArch/mGBA ROM saves (ROM-driven; one PROPFIND per system with ROMs) --
    {
        std::vector<TitleInfo> roms = scan_rom_titles();
        std::map<std::string, std::set<std::string> > rom_remote;
        std::map<std::string, bool> rom_remote_ok;
        int rom_hidden = 0, rom_kept = 0;
        for (size_t i = 0; i < roms.size(); i++) {
            TitleInfo& r = roms[i];
            if (!rom_remote_ok.count(r.system))
                rom_remote_ok[r.system] =
                    fetch_remote_game_set(dav, r.system.c_str(), rom_remote[r.system]);
            if (rom_remote_ok[r.system]) {
                r.has_remote = is_key_in_remote_set(r.rom_id, rom_remote[r.system]);
                if (!r.has_remote && r.save_paths.empty()) {
                    printf("[titles] hiding ROM %s -- no local save, no remote backup\n",
                           r.rom_file_name.c_str());
                    rom_hidden++;
                    continue;
                }
            }
            titles.push_back(r);
            rom_kept++;
        }
        printf("[titles] ROM source: %d kept, %d hidden (of %zu scanned)\n",
               rom_kept, rom_hidden, roms.size());
    }

    // 3DS parity: ns titles are now name-sorted too (previously ns record order).
    std::stable_sort(titles.begin(), titles.end(),
                     [](const TitleInfo& a, const TitleInfo& b) {
                         return title_name_less(a.name, b.name);
                     });

    printf("[titles] extracted %zu titles (%d with icons, %d hidden, %d with remote backup%s)\n",
           titles.size(), icons_found, hidden, via_remote,
           filter_active ? "" : ", remote set unavailable: fail-open");
    return titles;
}

// Recursively walk a directory and collect all files as (relative_path, content) pairs.
typedef std::vector<std::pair<std::string, std::vector<uint8_t>>> WalkedFiles;

static void walk_dir(const char* base, const char* rel, WalkedFiles* out,
                     long long* max_mtime) {
    std::string full = std::string(base);
    if (rel[0] != '\0') {
        full += "/";
        full += rel;
    }

    DIR* d = opendir(full.c_str());
    if (!d) return;

    struct dirent* ent;
    while ((ent = readdir(d)) != nullptr) {
        if (strcmp(ent->d_name, ".") == 0 || strcmp(ent->d_name, "..") == 0)
            continue;

        std::string child_rel;
        if (rel[0] != '\0') {
            child_rel = std::string(rel) + "/" + ent->d_name;
        } else {
            child_rel = ent->d_name;
        }

        std::string child_full = std::string(base) + "/" + child_rel;

        struct stat st;
        if (stat(child_full.c_str(), &st) != 0) continue;

        if (S_ISDIR(st.st_mode)) {
            walk_dir(base, child_rel.c_str(), out, max_mtime);
        } else if (S_ISREG(st.st_mode)) {
            FILE* f = fopen(child_full.c_str(), "rb");
            if (!f) continue;
            std::vector<uint8_t> content(static_cast<size_t>(st.st_size));
            if (st.st_size > 0) {
                size_t got = fread(content.data(), 1, content.size(), f);
                if (got != content.size()) {
                    fclose(f);
                    continue; // short read — skip this file
                }
            }
            fclose(f);
            if ((long long)st.st_mtime > *max_mtime) *max_mtime = (long long)st.st_mtime;
            out->push_back({child_rel, content});
        }
    }
    closedir(d);
}

static const char* save_kind_name(SwitchSaveKind kind) {
    return kind == SaveDevice ? "device" : "account";
}

static Result mount_save(const char* name, u64 title_id, AccountUid uid, SwitchSaveKind kind) {
    return kind == SaveDevice ? fsdevMountDeviceSaveData(name, title_id)
                              : fsdevMountSaveData(name, title_id, uid);
}

// Mount + walk one save into `out` under "<title>/<slot>/<rel>". false when it does not mount.
static bool extract_slot(const TitleInfo& title, AccountUid uid, SwitchSaveKind kind,
                         WalkedFiles* out, long long* max_mtime) {
    Result rc = mount_save("save", title.title_id, uid, kind);
    if (R_FAILED(rc)) {
        // 0x7D402 (TargetNotFound) = no such save for this title(+user): expected for most device saves
        printf("[saves] %s: no %s save (mount rc=0x%X)\n", title.name.c_str(), save_kind_name(kind), rc);
        return false;
    }
    WalkedFiles files;
    walk_dir("save:", "", &files, max_mtime);
    fsdevUnmountDevice("save");
    const char* slot = save_kind_slot(kind);
    printf("[saves] %s save %016lX: %zu file(s) -> slot=%s\n", save_kind_name(kind),
           (unsigned long)title.title_id, files.size(), slot);
    for (auto& f : files) out->push_back({title.name + "/" + slot + "/" + f.first, std::move(f.second)});
    return true;
}

std::vector<uint8_t> extract_save_json(const TitleInfo& title, AccountUid uid, std::string* local_mtime) {
    WalkedFiles wrapped;
    long long max_mtime = 0;
    for (SwitchSaveKind kind : SWITCH_SAVE_KINDS) extract_slot(title, uid, kind, &wrapped, &max_mtime);

    if (local_mtime) {
        *local_mtime = plausible_mtime_iso(max_mtime, (long long)time(nullptr));
        printf("[saves] %s: newest file mtime=%lld -> '%s'\n", title.name.c_str(), max_mtime,
               local_mtime->empty() ? "(unusable -> NewestWins treated as Prompt)" : local_mtime->c_str());
    }

    if (wrapped.empty()) return std::vector<uint8_t>();

    std::vector<uint8_t> tree = file_tree_encode(wrapped);
    printf("[saves] extracted %zu files -> file tree %zu bytes\n", wrapped.size(), tree.size());
    return tree;
}

bool get_active_account(AccountUid* out_uid) {
    if (R_FAILED(accountInitialize(AccountServiceType_Administrator))) {
        printf("accountInitialize failed\n");
        return false;
    }

    Result rc = accountGetPreselectedUser(out_uid);
    if (R_FAILED(rc) || !accountUidIsValid(out_uid)) {
        rc = accountGetLastOpenedUser(out_uid);
    }
    accountExit();

    if (R_FAILED(rc) || !accountUidIsValid(out_uid)) {
        printf("No valid user account found\n");
        return false;
    }
    return true;
}

// Nickname of one account through an open account service; "" when unavailable.
static std::string profile_nickname(AccountUid uid) {
    AccountProfile profile;
    Result rc = accountGetProfile(&profile, uid);
    if (R_FAILED(rc)) {
        printf("[user] accountGetProfile failed rc=0x%x\n", rc);
        return "";
    }
    AccountProfileBase base;
    memset(&base, 0, sizeof base);
    rc = accountProfileGet(&profile, nullptr, &base);
    accountProfileClose(&profile);
    if (R_FAILED(rc)) {
        printf("[user] accountProfileGet failed rc=0x%x\n", rc);
        return "";
    }
    size_t len = 0;
    while (len < sizeof base.nickname && base.nickname[len] != '\0') len++;
    return std::string(base.nickname, len);
}

std::vector<SwitchAccount> list_accounts() {
    std::vector<SwitchAccount> out;
    Result rc = accountInitialize(AccountServiceType_Administrator);
    if (R_FAILED(rc)) {
        printf("[user] list accounts: accountInitialize failed rc=0x%x\n", rc);
        return out;
    }
    AccountUid uids[ACC_USER_LIST_SIZE];
    s32 total = 0;
    rc = accountListAllUsers(uids, ACC_USER_LIST_SIZE, &total);
    if (R_FAILED(rc)) {
        printf("[user] accountListAllUsers failed rc=0x%x\n", rc);
    } else {
        for (s32 i = 0; i < total && i < ACC_USER_LIST_SIZE; i++) {
            if (!accountUidIsValid(&uids[i])) continue;
            SwitchAccount a;
            a.uid = uids[i];
            a.nickname = profile_nickname(uids[i]);
            out.push_back(a);
        }
    }
    accountExit();
    printf("[user] %zu console account(s) listed\n", out.size());
    return out;
}

std::string account_nickname(AccountUid uid) {
    Result rc = accountInitialize(AccountServiceType_Administrator);
    if (R_FAILED(rc)) {
        printf("[user] account nickname: accountInitialize failed rc=0x%x\n", rc);
        return "";
    }
    std::string name = profile_nickname(uid);
    accountExit();
    printf("[user] account nickname %s\n", name.empty() ? "unavailable" : "read");
    return name;
}

std::string current_utc_time() {
    time_t now = time(nullptr);
    struct tm t;
    gmtime_r(&now, &t);
    char buf[32];
    strftime(buf, sizeof(buf), "%Y-%m-%dT%H:%M:%SZ", &t);
    return buf;
}

std::string get_device_id() {
    const char* path = "sdmc:/waystone/device_id.txt";
    const char* dir = "sdmc:/waystone";

    // Try to read existing ID
    FILE* f = fopen(path, "r");
    if (f) {
        char buf[65] = {};
        size_t n = fread(buf, 1, 64, f);
        fclose(f);
        if (n >= 16) return std::string(buf, n);
    }

    // Generate new random ID (32 hex chars = 16 random bytes)
    uint8_t rand_bytes[16];
    randomGet(rand_bytes, sizeof(rand_bytes));
    char hex[33];
    for (int i = 0; i < 16; i++) {
        snprintf(hex + i * 2, 3, "%02x", rand_bytes[i]);
    }

    // Persist to SD card
    mkdir(dir, 0755);
    f = fopen(path, "w");
    if (f) {
        fwrite(hex, 1, 32, f);
        fclose(f);
    }

    return std::string(hex, 32);
}

int write_save_files(u64 title_id, AccountUid uid, SwitchSaveKind kind,
                     const uint8_t* ft_ptr, size_t ft_len) {
    std::vector<FileTreeEntry> entries;
    if (!file_tree_decode(ft_ptr, ft_len, &entries)) {
        printf("[saves] write_save_files: file_tree_decode failed (%zu bytes)\n", ft_len);
        return -1;
    }

    Result rc = mount_save("save", title_id, uid, kind);
    if (R_FAILED(rc)) {
        printf("[saves] write_save_files: mount %s save tid=%016lX failed: 0x%X\n",
               save_kind_name(kind), (unsigned long)title_id, rc);
        return -1;
    }
    printf("[saves] write_save_files: %s save tid=%016lX, %zu files\n", save_kind_name(kind),
           (unsigned long)title_id, entries.size());

    int ret = 0;

    for (size_t e = 0; e < entries.size(); e++) {
        const std::string& path = entries[e].first;
        const std::vector<uint8_t>& bytes = entries[e].second;

        if (path.empty()) {
            printf("  write_save_files: missing path in file entry\n");
            ret = -1;
            continue;
        }

        // Create parent directories under save:/ (split path on '/').
        size_t last_slash = path.rfind('/');
        if (last_slash != std::string::npos && last_slash > 0) {
            std::string dir_part = path.substr(0, last_slash);
            std::string accumulated = "save:";
            size_t start = 0;
            while (start < dir_part.size()) {
                size_t end = dir_part.find('/', start);
                if (end == std::string::npos) end = dir_part.size();
                if (end > start) {
                    accumulated += "/" + dir_part.substr(start, end - start);
                    mkdir(accumulated.c_str(), 0755); // ignore if already exists
                }
                start = end + 1;
            }
        }

        std::string full_path = "save:/" + path;
        FILE* f = fopen(full_path.c_str(), "wb");
        if (!f) {
            printf("  write_save_files: fopen failed for %s\n", path.c_str());
            ret = -1;
            continue;
        }
        if (!bytes.empty()) {
            size_t written = fwrite(bytes.data(), 1, bytes.size(), f);
            if (written != bytes.size()) {
                printf("  write_save_files: fwrite short write for %s\n", path.c_str());
                fclose(f);
                ret = -1;
                continue;
            }
        }
        fclose(f);
    }

    // REQUIRED: flush pending writes to the underlying FsFileSystem.
    Result crc = fsdevCommitDevice("save");
    printf("[saves] write_save_files: commit %s save rc=0x%X, result=%d\n", save_kind_name(kind), crc, ret);
    if (R_FAILED(crc)) ret = -1;
    fsdevUnmountDevice("save");
    return ret;
}
