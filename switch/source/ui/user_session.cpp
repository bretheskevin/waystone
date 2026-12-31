#include "user_session.h"
#include "account_map.h"
#include "list_picker_activity.h"
#include "loading_activity.h"
#include "swkbd_util.h"
#include "worker_reaper.h"
#include "kit/toast.h"
#include <borealis.hpp>
#include <cstdio>
#include <cstring>

static std::string uid_hex(AccountUid uid) {
    static_assert(sizeof(AccountUid) == 16, "AccountUid is 128 bits");
    return account_uid_hex(reinterpret_cast<const uint8_t*>(&uid));
}

static bool same_uid(const AccountUid& a, const AccountUid& b) {
    return memcmp(&a, &b, sizeof a) == 0;
}

WebDavCfg session_root_cfg(const Session* session) {
    return WebDavCfg{session->config.server_url.c_str(), session->dav.user.c_str(),
                     session->dav.pass.c_str()};
}

void apply_session_user(Session* session, const WsUser& user) {
    session->user = user;
    session->dav.server_url = user_dav_url(session->config.server_url, user.slug);
    printf("[session] sync space -> users/%s ('%s')%s\n", user.slug.c_str(), user.name.c_str(),
           session->dav.server_url.empty() ? " FAILED: no URL" : "");
}

bool lookup_account_user(AccountUid uid, WsUser* out) {
    AccountMap map;
    load_account_map(ACCOUNT_MAP_PATH, &map);
    const std::string hex = uid_hex(uid);
    bool found = account_map_lookup(map, hex, out);
    if (found)
        printf("[user] account %s -> users/%s ('%s')\n", hex.c_str(), out->slug.c_str(), out->name.c_str());
    else
        printf("[user] account %s has no Waystone user yet\n", hex.c_str());
    return found;
}

bool remember_account_user(AccountUid uid, const WsUser& user) {
    AccountMap map;
    load_account_map(ACCOUNT_MAP_PATH, &map);
    const std::string hex = uid_hex(uid);
    account_map_set(&map, hex, user);
    bool ok = save_account_map(ACCOUNT_MAP_PATH, map);
    printf("[user] account %s mapped to users/%s: %s\n", hex.c_str(), user.slug.c_str(),
           ok ? "saved" : "save FAILED (asked again next boot)");
    return ok;
}

void forget_account_users() {
    int rc = remove(ACCOUNT_MAP_PATH);
    printf("[user] account map %s %s\n", ACCOUNT_MAP_PATH, rc == 0 ? "removed" : "absent or not removed");
}

// Worker thread: the picked (or new) user becomes the account's user, then the session opens.
static LoadingActivity::LoadResult adopt_user(Session* session, const WsUser& picked, bool is_new,
                                             const std::string& new_name) {
    WsUser user = picked;
    if (is_new) {
        printf("[user] creating user '%s' for the account\n", new_name.c_str());
        if (!create_user(session_root_cfg(session), new_name, &user)) {
            printf("[user] create user '%s' FAILED\n", new_name.c_str());
            LoadingActivity::LoadResult r;
            r.error = "Could not create the user \"" + new_name + "\"";
            return r;
        }
    }
    remember_account_user(session->uid, user);
    return open_user_session(session);
}

void push_user_picker(Session* session, const std::vector<WsUser>& users, bool cancellable) {
    std::vector<ListPickerActivity::Row> rows;
    for (size_t i = 0; i < users.size(); i++) {
        const bool current = users[i].slug == session->user.slug;
        rows.push_back({users[i].name, current ? "current" : ""});
    }
    rows.push_back({"New user", ""});
    const std::string account = session->account_name.empty() ? "this account" : session->account_name;
    const std::string heading = "Whose saves does " + account +
                                " sync? Each Waystone user has their own saves on the server.";
    printf("[ui] user picker: %zu user(s) for account '%s'\n", users.size(), account.c_str());

    auto on_pick = [session, users](size_t i) {
        if (refuse_if_busy(BusyScope::Credentials, session, "[ui] user picker:", "user choice")) return;
        WsUser picked;
        bool is_new = i >= users.size();
        std::string name;
        if (is_new) {
            name = swkbd_prompt("Name of the new Waystone user", session->account_name, false);
            if (name.empty()) {
                printf("[ui] user picker: new user cancelled (empty name)\n");
                return;
            }
        } else {
            picked = users[i];
        }
        printf("[ui] user picker: %s -> LoadingActivity\n", is_new ? "new user" : picked.slug.c_str());
        auto worker = [session, picked, is_new, name]() { return adopt_user(session, picked, is_new, name); };
        brls::Application::pushActivity(new LoadingActivity(session, worker));
    };
    brls::Application::pushActivity(new ListPickerActivity("Waystone user", heading, rows, cancellable, on_pick));
}

void push_account_picker(Session* session) {
    std::vector<SwitchAccount> accounts = list_accounts();
    if (accounts.empty()) {
        printf("[ui] account picker: no account listed\n");
        ws_toast("Could not list the accounts of this console");
        return;
    }
    std::vector<ListPickerActivity::Row> rows;
    for (size_t i = 0; i < accounts.size(); i++) {
        const std::string name = accounts[i].nickname.empty() ? uid_hex(accounts[i].uid) : accounts[i].nickname;
        rows.push_back({name, same_uid(accounts[i].uid, session->uid) ? "current" : ""});
    }
    auto on_pick = [session, accounts](size_t i) {
        if (same_uid(accounts[i].uid, session->uid)) {
            printf("[ui] account picker: current account kept\n");
            brls::Application::popActivity();
            return;
        }
        if (refuse_if_busy(BusyScope::Credentials, session, "[ui] account picker:", "account switch")) return;
        printf("[session] account switch -> %s\n", uid_hex(accounts[i].uid).c_str());
        session->uid = accounts[i].uid;
        session->account_name = accounts[i].nickname;
        session->user = WsUser();
        auto worker = [session]() { return open_user_session(session); };
        brls::Application::pushActivity(new LoadingActivity(session, worker));
    };
    brls::Application::pushActivity(new ListPickerActivity(
        "Account", "Choose the console account whose saves Waystone syncs.", rows, true, on_pick));
}
