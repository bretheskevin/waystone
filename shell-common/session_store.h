#ifndef WAYSTONE_SESSION_STORE_H
#define WAYSTONE_SESSION_STORE_H

#include <cstddef>
#include <cstdint>
#include <cstdio>
#include <string>
#include "secure_clear.h"
#include "wsconfig.h"

// Platform-specific device key accessor.
// Switch: splGetConfig(SplConfigItem_DeviceId) -> 8-byte hardware ID.
// 3DS: cfguGetConfigInfoBlk2(0x00090001) -> unique console ID.
// Set once at startup before calling session_store_save/load.
typedef bool (*DeviceKeyFn)(uint8_t* out_key, size_t* out_len);
void session_store_set_device_key_fn(DeviceKeyFn fn);

// Path: sdmc:/waystone/session.bin
static constexpr const char* SESSION_STORE_PATH = "sdmc:/waystone/session.bin";

// session.bin holds the WebDAV password only, obfuscated with a keystream derived from the device
// key (format "WS02"). An older or unreadable file is treated as no session.

// Save the WebDAV password to session.bin. Returns true on success.
bool session_store_save(const std::string& webdav_pass);

// Load the WebDAV password from session.bin. false (pass_out cleared, reason logged) when the
// file is missing, has another format version, is corrupt or comes from another device.
bool session_store_load(std::string& pass_out);

// Returns true if session.bin exists and is non-empty.
bool session_store_exists();

// Delete session.bin. Zeroizes the file content before unlinking.
void session_store_clear();

// session_store_save with a [session] outcome line. false on failure.
bool persist_session(const std::string& webdav_pass);

// Log out / Forget server: deletes session.bin and wipes the WebDAV user + password in place.
// Logs its own outcome.
void session_drop_login(std::string& dav_user, std::string& dav_pass);

// Settings "WebDAV password" value: masked, never the secret itself.
inline std::string webdav_pass_mask(const std::string& pass) {
    return pass.empty() ? "not set" : "\xe2\x80\xa2\xe2\x80\xa2\xe2\x80\xa2\xe2\x80\xa2\xe2\x80\xa2\xe2\x80\xa2\xe2\x80\xa2\xe2\x80\xa2";
}

inline std::string webdav_pass_label(const std::string& pass) {
    return "WebDAV password: " + webdav_pass_mask(pass);
}

// Settings "WebDAV password" edit: replaces `current` in place (old bytes wiped) with `entered`,
// re-persists session.bin, then wipes `entered`. Empty input changes nothing. Returns true when
// the password changed.
inline bool update_webdav_pass(std::string& current, std::string& entered) {
    if (entered.empty()) {
        printf("[session] webdav password unchanged (empty input)\n");
        return false;
    }
    zeroize_string(current);
    current = entered;
    zeroize_string(entered);
    bool persisted = persist_session(current);
    printf("[session] webdav password updated (persisted=%d)\n", persisted ? 1 : 0);
    return true;
}

// Setup's last step, once the login check passed: writes config.json (server + username) and
// session.bin, each outcome logged. false when either write failed.
inline bool persist_setup_login(const WaystoneShellConfig& cfg, const char* config_path,
                                const std::string& webdav_pass) {
    bool cfg_ok = wsconfig_save(cfg, config_path);
    printf("[session] setup: config.json save %s\n", cfg_ok ? "ok" : "FAILED");
    bool session_ok = persist_session(webdav_pass);
    return cfg_ok && session_ok;
}

// Forget server: session_drop_login, then config.json saved without the server URL, so the next
// boot opens setup instead of this server's log-in screen (username and settings kept). `cfg`
// itself is left untouched: it pre-fills this run's setup. false when config.json was not written.
inline bool forget_server_login(const WaystoneShellConfig& cfg, const char* config_path,
                                std::string& dav_user, std::string& dav_pass) {
    session_drop_login(dav_user, dav_pass);
    WaystoneShellConfig forgotten = cfg;
    forgotten.server_url.clear();
    bool ok = wsconfig_save(forgotten, config_path);
    printf("[session] forget server: config.json server cleared %s\n", ok ? "ok" : "FAILED");
    return ok;
}

#endif
