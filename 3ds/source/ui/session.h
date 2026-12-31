#pragma once
#include <string>
#include <cstdio>
#include "net.h"
#include "users.h"
#include "wsconfig.h"
#include "secure_clear.h"

// Owns the server/user/pass strings backing the WebDavCfg pointers.
struct OwnedWebDavCfg {
    std::string server_url;
    std::string user;
    std::string pass;  // RAM-only secret

    // Positional init: server_url -> base_url, user -> user, pass -> pass.
    WebDavCfg as_cfg() const {
        return WebDavCfg{server_url.c_str(), user.c_str(), pass.c_str()};
    }

    ~OwnedWebDavCfg() { zeroize_string(pass); }

    OwnedWebDavCfg() {}
private:
    OwnedWebDavCfg(const OwnedWebDavCfg&);
    OwnedWebDavCfg& operator=(const OwnedWebDavCfg&);
};

struct Session {
    std::string device_id;
    OwnedWebDavCfg dav;
    WaystoneShellConfig config;
    std::string config_path;  // "sdmc:/waystone/config.json"

    Session() {}
private:
    Session(const Session&);
    Session& operator=(const Session&);
};

// Root WebDAV cfg (config.server_url + the session's login): login check, user list/creation,
// ensure_user_space. Borrows the session's strings.
inline WebDavCfg session_root_cfg(const Session* s) {
    return WebDavCfg{s->config.server_url.c_str(), s->dav.user.c_str(), s->dav.pass.c_str()};
}

// The one place the sync URL is set: dav.server_url = <config.server_url>/users/<config.user_slug>.
// false (URL cleared) when no user is chosen or the URL cannot be built.
inline bool apply_session_user(Session* s) {
    s->dav.server_url = s->config.user_slug.empty()
                            ? std::string()
                            : user_dav_url(s->config.server_url, s->config.user_slug);
    printf("[session] sync space -> users/%s ('%s')%s\n", s->config.user_slug.c_str(),
           s->config.user_name.c_str(), s->dav.server_url.empty() ? " FAILED: no URL" : "");
    return !s->dav.server_url.empty();
}
