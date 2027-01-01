// Multi-user preview modes: user-picker (boot, not cancellable), account-picker (Settings).
#include "registry.h"
#include <borealis.hpp>
#include "session.h"
#include "user_session.h"
#include <vector>

static void run_user_picker(Session& session) {
    session.account_name = "Kevin";
    std::vector<WsUser> users;
    users.push_back(WsUser{"alice", "Alice"});
    users.push_back(WsUser{"bob", "Bob"});
    push_user_picker(&session, users, false);
}

static void run_account_picker(Session& session) {
    push_account_picker(&session);
}

static PreviewModeReg reg_user_picker("user-picker", &run_user_picker);
static PreviewModeReg reg_account_picker("account-picker", &run_account_picker);
