#pragma once
#include <string>
#include <vector>
#include "session.h"
#include "users.h"

// Root WebDAV cfg (config.server_url + the session's login): login check, user list/creation,
// ensure_user_space. Borrows the session's strings.
WebDavCfg session_root_cfg(const Session* session);

// The one place the sync URL is set: session->user = user, dav.server_url =
// <config.server_url>/users/<slug>.
void apply_session_user(Session* session, const WsUser& user);

// accounts.tsv lookup / store for one console account (logged [user]).
bool lookup_account_user(AccountUid uid, WsUser* out);
bool remember_account_user(AccountUid uid, const WsUser& user);
// Forget server: the map names users of the forgotten server.
void forget_account_users();

// Main thread: the user picker for session->uid (existing users + "New user", whose name
// defaults to session->account_name). A pick creates the user if new, stores the mapping and
// opens the session on a LoadingActivity. cancellable: B returns to the activity below.
void push_user_picker(Session* session, const std::vector<WsUser>& users, bool cancellable);

// Main thread: picker of the console accounts; a pick sets session->uid and reopens the session
// (mapped user or user picker, then a fresh title list). Refused while a worker borrows the session.
void push_account_picker(Session* session);
