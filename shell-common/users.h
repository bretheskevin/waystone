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

// PROPFIND users/ then GET each child's user.json (name; the slug when absent). Sorted by name,
// case-insensitively. A missing users/ (404) is an empty list. false on a transport error.
bool list_users(const WebDavCfg& root, std::vector<WsUser>* out);

// users/<slug of name>/ created, user.json written only when absent; *out gets the stored name
// when one was already there. false on a blank name or a server error.
bool create_user(const WebDavCfg& root, const std::string& name, WsUser* out);

// MKCOL users/<slug> (and users/) when missing. false on a blank slug or a server error.
bool ensure_user_space(const WebDavCfg& root, const std::string& slug);

// <server_url>/users/<slug>: the WebDAV base URL the sync of that user runs with ("" for an
// empty slug or on error).
std::string user_dav_url(const std::string& server_url, const std::string& slug);

// Root WebDAV cfg of a console session (its config.server_url + its WebDAV login, dav.user and
// dav.pass): the login check, listing/creating users and ensure_user_space. Borrows the
// session's strings.
template <class ConsoleSession>
WebDavCfg session_root_cfg(const ConsoleSession* s) {
    return WebDavCfg{s->config.server_url.c_str(), s->dav.user.c_str(), s->dav.pass.c_str()};
}

#endif
