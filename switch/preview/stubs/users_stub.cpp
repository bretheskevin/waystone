// Preview stubs for shell-common/users.h (net.cpp is not linked into the preview): two users,
// creation echoes the name, the user URL is <server>/users/<slug>.
#include "users.h"
#include <cstdio>

bool list_users(const WebDavCfg&, std::vector<WsUser>* out) {
    out->clear();
    out->push_back(WsUser{"alice", "Alice"});
    out->push_back(WsUser{"bob", "Bob"});
    printf("[user] preview stub: %zu user(s)\n", out->size());
    return true;
}

bool create_user(const WebDavCfg&, const std::string& name, WsUser* out) {
    if (name.empty()) return false;
    out->slug = name;
    out->name = name;
    return true;
}

bool ensure_user_space(const WebDavCfg&, const std::string& slug) { return !slug.empty(); }

std::string user_dav_url(const std::string& server_url, const std::string& slug) {
    return slug.empty() ? std::string() : server_url + "/users/" + slug;
}

std::string session_sync_url(const std::string& server_url, const std::string& slug,
                             const std::string& name) {
    printf("[session] preview stub: sync space -> users/%s ('%s')\n", slug.c_str(), name.c_str());
    return user_dav_url(server_url, slug);
}

void prepare_user_space(const WebDavCfg&, const std::string&) {}
