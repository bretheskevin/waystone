#include "unlock_activity.h"
#include "loading_activity.h"
#include "session_store.h"
#include "setup_activity.h"
#include "keymap_switch.h"
#include "kit/confirm_dialog.h"
#include "kit/overlay.h"
#include <cstdio>

UnlockActivity::UnlockActivity(Session* session)
    : WizardActivity(NUM_VALUES), session_(session) {
    printf("[session] log-in screen (server %s)\n",
           session->config.server_url.empty() ? "unset" : "set");
    add_ticker([this] { run_forget(); });
}

UnlockActivity::~UnlockActivity() {
    *alive_ = false;
}

std::vector<WizardStepDef> UnlockActivity::get_steps() const {
    return {{login_title(), "",
             {{FIELD_PASSWORD, "WebDAV Password", true, "not set", login_password_hint()}}}};
}

std::string UnlockActivity::finish_label() const { return login_finish_label(); }

std::string UnlockActivity::wizard_title() const { return login_title(); }

bool UnlockActivity::validate_step(size_t /*step*/) {
    error_.clear();
    if (values_[FIELD_PASSWORD].empty()) {
        error_ = "WebDAV password is required";
        return false;
    }
    return true;
}

void UnlockActivity::on_finish() { do_login(); }

void UnlockActivity::register_extra_actions() {
    registerAction(ws_label(WsAction::ForgetServer), ws_brls(WsAction::ForgetServer),
                   [this](brls::View*) {
        request_forget();
        return true;
    });
    register_update_check(&update_, "login", [] { return true; });
}

std::vector<WsAction> UnlockActivity::extra_hint_actions() const {
    return login_extra_actions();
}

void UnlockActivity::request_forget() {
    if (forget_pending_ || forget_done_) {
        printf("[ui] login: forget ignored (already %s)\n", forget_done_ ? "done" : "pending");
        return;
    }
    if (update_.busy()) {
        printf("[ui] login: forget ignored: update in progress\n");
        return;
    }
    printf("[ui] login: forget requested -> confirm dialog\n");
    OverlayActivity::push(new ConfirmDialog(
        forget_server_title(), forget_server_detail(),
        ws_if_alive(alive_, "forget", [this] {
            printf("[ui] login: forget confirmed (runs next frame)\n");
            forget_pending_ = true;
        }),
        ws_if_alive(alive_, "forget cancel", [] { printf("[ui] login: forget cancelled\n"); }),
        WsAction::Confirm, forget_server_confirm_label(), nullptr));
}

// Pump ticker: runs on the frame after the confirm, never inside the dialog's action.
void UnlockActivity::run_forget() {
    if (!forget_pending_ || forget_done_) return;
    forget_pending_ = false;
    forget_done_    = true;
    printf("[ui] login: forgetting server (device=%s)\n", session_->device_id.c_str());
    bool ok = forget_server_login(session_->config, session_->config_path.c_str(),
                                  session_->dav.user, session_->dav.pass);
    zeroize_secrets();
    printf("[ui] login: forget %s -> SetupActivity (pushed, login stays below)\n",
           ok ? "done" : "partially FAILED");
    brls::Application::pushActivity(new SetupActivity(session_));
}

// The login check + title listing block on the network: they run on LoadingActivity's worker.
void UnlockActivity::do_login() {
    std::string password_copy = values_[FIELD_PASSWORD];
    Session* session = session_;

    auto worker = [session, pwd = std::move(password_copy)]() mutable
        -> LoadingActivity::LoadResult {
        printf("[session] log in start\n");
        session->dav.server_url = session->config.server_url;
        session->dav.user       = session->config.username;
        session->dav.pass       = std::move(pwd);
        zeroize_string(pwd);

        int rc = webdav_check_login(session->dav.as_cfg());
        if (rc != 0) {
            printf("[session] log in failed (rc=%d)\n", rc);
            zeroize_string(session->dav.pass);
            return {false, login_failed_message(rc), {}};
        }
        printf("[session] log in ok\n");
        persist_session(session->dav.pass);
        return {true, "", load_titles_after_sign_in(session)};
    };

    zeroize_string(values_[FIELD_PASSWORD]);

    brls::Application::pushActivity(new LoadingActivity(session_, std::move(worker)));
}
