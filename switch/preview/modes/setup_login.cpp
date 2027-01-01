// Setup login-step modes: setup-login-ok, setup-login-error. They start on the filled WebDAV
// Login step and press Finish, so the real login check -> result path runs against the stubbed
// check (preview/stubs/login_check_stub.cpp).
#include "registry.h"
#include "kit_preview.h"
#include "setup_activity.h"
#include <vector>

extern int g_preview_login_rc;

static void push_login(Session& session, int login_rc) {
    g_preview_login_rc = login_rc;
    preview_seed_session(session);
    auto* act = new PreviewLoginSetupActivity(&session);
    act->preset_login("hunter2");
    brls::Application::pushActivity(act);
    preview_press_after(PREVIEW_READY_DELAY_MS, {ws_brls(WsAction::WizardNext)});
}

static void run_setup_login_ok(Session& s) { push_login(s, 0); }

static void run_setup_login_error(Session& s) { push_login(s, 401); }

static PreviewModeReg reg_setup_login_ok("setup-login-ok", &run_setup_login_ok);
static PreviewModeReg reg_setup_login_error("setup-login-error", &run_setup_login_error);
