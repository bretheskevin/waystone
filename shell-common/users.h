#ifndef WAYSTONE_USERS_H
#define WAYSTONE_USERS_H

#include <string>
#include <vector>
#include "net.h"

// Several people share one server: each has a save space users/<slug>/ under the server root,
// named by users/<slug>/user.json ({"name":...}). The sync runs with user_dav_url as base URL;
// the calls below take the ROOT cfg (the plain server URL). All block on the network.
struct WsUser {
    std::string slug;
    std::string name;
};

// A session whose user's sync URL cannot be built (user_dav_url failed) reports this.
static const char* const USER_SPACE_URL_ERROR = "Could not build the address of your saves";
// Keyboard title of the pickers' "New user" row.
static const char* const NEW_USER_PROMPT = "Name of the new Waystone user";

// PROPFIND users/ then GET each child's user.json (name; the slug when absent). Sorted by name,
// case-insensitively. A missing users/ (404) is an empty list. false on a transport error.
bool list_users(const WebDavCfg& root, std::vector<WsUser>* out);

// users/<slug of name>/ created, user.json written only when absent; *out gets the stored name
// when one was already there (the trimmed typed name when it holds none, like the Rust
// sync::users::create_user). false on a blank name or a server error.
bool create_user(const WebDavCfg& root, const std::string& name, WsUser* out);

// MKCOL users/<slug> (and users/) when missing. false on a blank slug or a server error.
bool ensure_user_space(const WebDavCfg& root, const std::string& slug);

// <server_url>/users/<slug>: the WebDAV base URL the sync of that user runs with ("" for an
// empty slug or on error).
std::string user_dav_url(const std::string& server_url, const std::string& slug);

// The sync base URL a session moves to for the user (slug, display name): user_dav_url, logged
// [session]; "" (sync space cleared, logged) for an empty slug or when it cannot be built.
std::string session_sync_url(const std::string& server_url, const std::string& slug,
                             const std::string& name);

// ensure_user_space when a session opens: a failure is only logged (the sync creates the folder).
void prepare_user_space(const WebDavCfg& root, const std::string& slug);

// Root WebDAV cfg of a console session (its config.server_url + its WebDAV login, dav.user and
// dav.pass): the login check, listing/creating users and ensure_user_space. Borrows the
// session's strings.
template <class ConsoleSession>
WebDavCfg session_root_cfg(const ConsoleSession* s) {
    return WebDavCfg{s->config.server_url.c_str(), s->dav.user.c_str(), s->dav.pass.c_str()};
}

#endif
