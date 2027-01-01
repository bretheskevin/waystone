#pragma once
#include <functional>
#include <string>
#include "net.h"
#include "saves.h"
#include "users.h"
#include "wsconfig.h"
#include "secure_clear.h"

// Owns the server/user/pass strings backing the WebDavCfg pointers.
struct OwnedWebDavCfg {
    std::string server_url;
    std::string user;
    std::string pass;  // RAM-only secret

    WebDavCfg as_cfg() const {
        return WebDavCfg{server_url.c_str(), user.c_str(), pass.c_str()};
    }

    ~OwnedWebDavCfg() { zeroize_string(pass); }

    OwnedWebDavCfg() = default;
    OwnedWebDavCfg(const OwnedWebDavCfg&) = delete;
    OwnedWebDavCfg& operator=(const OwnedWebDavCfg&) = delete;
    OwnedWebDavCfg(OwnedWebDavCfg&&) = delete;
    OwnedWebDavCfg& operator=(OwnedWebDavCfg&&) = delete;
};

// dav.server_url is the SYNC base URL, <server>/users/<slug> (apply_session_user); the plain
// config.server_url is the root, for the login check and the user list only (session_root_cfg).
struct Session {
    AccountUid uid = {};
    std::string account_name;  // nickname of uid ("" when unread)
    // Waystone user of uid (accounts.tsv); dav.server_url is that user's space once it is set.
    WsUser user;
    std::string device_id;
    OwnedWebDavCfg dav;
    WaystoneShellConfig config;
    std::string config_path;  // e.g. "sdmc:/waystone/config.json"
    // Set by the dashboard: true while a sync or conflict-scan worker (which borrows the session) runs.
    std::function<bool()> sync_busy;
    // Set by the dashboard: true while a SyncController (Sync All or single-title) runs.
    std::function<bool()> sync_running;

    Session() = default;
    Session(const Session&) = delete;
    Session& operator=(const Session&) = delete;
};
