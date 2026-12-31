#include "unlock_screen.h"
#include "setup_screen.h"
#include "loading_screen.h"
#include "session_store.h"
#include "app.h"
#include "theme.h"
#include "worker_thread.h"
#include "setup_model.h"
#include "widgets.h"
#include "keymap_3ds.h"
#include <cstdio>

struct LoginWorkerCtx {
    UnlockScreen* self;
    std::string   server_url, user, pass;
};

UnlockScreen::UnlockScreen(Session* session)
    : session_(session),
      wizard_(make_steps(), NUM_VALUES),
      logging_in_(false), login_done_(false), login_thread_(NULL),
      login_rc_(-1), forget_confirm_(false) {
    wizard_.set_extra_hint_actions(login_extra_actions());
    printf("[session] log-in screen created (server %s)\n",
           session->config.server_url.empty() ? "unset" : "set");
}

UnlockScreen::~UnlockScreen() {
    if (logging_in_) {
        threadJoin(login_thread_, U64_MAX);
        threadFree(login_thread_);
    }
    wizard_.zeroize_secrets();
}

std::vector<WizardStepDef> UnlockScreen::make_steps() const {
    WizardFieldDef pwd_field;
    pwd_field.value_index = FIELD_PASSWORD;
    pwd_field.label       = "WebDAV Password";
    pwd_field.is_secret   = true;
    pwd_field.placeholder = "not set";
    pwd_field.hint        = login_password_hint();

    WizardStepDef step;
    step.title = login_title();
    step.hint  = pwd_field.hint;
    step.fields.push_back(pwd_field);

    std::vector<WizardStepDef> steps;
    steps.push_back(step);
    return steps;
}

bool UnlockScreen::validate() {
    wizard_.clear_error();
    if (wizard_.value(FIELD_PASSWORD).empty()) {
        wizard_.set_error("WebDAV password is required");
        return false;
    }
    return true;
}

void UnlockScreen::login_thread_entry(void* arg) {
    LoginWorkerCtx* ctx = static_cast<LoginWorkerCtx*>(arg);
    UnlockScreen* self = ctx->self;
    printf("[session] worker: log in check start\n");
    WebDavCfg cfg = {ctx->server_url.c_str(), ctx->user.c_str(), ctx->pass.c_str()};
    int rc = webdav_check_login(cfg);
    zeroize_string(ctx->pass);
    printf("[session] worker: log in check %s (rc=%d)\n", rc == 0 ? "ok" : "FAILED", rc);
    self->login_rc_ = rc;
    self->login_done_.store(true);
    delete ctx;
}

void UnlockScreen::do_login() {
    if (logging_in_) return;
    if (!validate()) return;

    logging_in_ = true;
    wizard_.set_status("Logging in... please wait");
    login_done_.store(false);
    login_rc_ = -1;

    LoginWorkerCtx* ctx = new LoginWorkerCtx();
    ctx->self       = this;
    ctx->server_url = session_->config.server_url;
    ctx->user       = session_->config.username;
    ctx->pass       = wizard_.value(FIELD_PASSWORD);

    printf("[session] do_login: starting worker thread\n");
    login_thread_ = start_worker_thread(login_thread_entry, ctx);
    if (!login_thread_) {
        printf("[session] do_login: worker thread create FAILED\n");
        zeroize_string(ctx->pass);
        delete ctx;
        logging_in_ = false;
        wizard_.set_error("Failed to create worker thread");
        wizard_.set_status("");
    }
}

void UnlockScreen::draw_top(C3D_RenderTarget* target) {
    wizard_.draw_top(target, App::instance().text_buf(), login_title());
}

void UnlockScreen::draw_bottom(C3D_RenderTarget* target) {
    C2D_TextBuf buf = App::instance().text_buf();
    if (!logging_in_ && update_.draw_banner(buf)) return;  // input is ignored while logging in
    if (forget_confirm_) {
        std::string hint = ws_confirm_cancel_hint(forget_server_confirm_label());
        draw_confirm_banner(buf, (float)SP_MD, 150.0f, forget_server_title(), forget_server_detail(),
                            0, 64.0f);
        draw_footer_hint(buf, hint.c_str());
        return;
    }
    wizard_.draw_bottom(target, buf, login_finish_label());
}

void UnlockScreen::forget_server() {
    printf("[ui] login: forget confirmed\n");
    bool ok = forget_server_login(session_->config, session_->config_path.c_str(),
                                  session_->dav.user, session_->dav.pass);
    printf("[ui] login: local login removed (config server cleared=%d)\n", ok ? 1 : 0);
    wizard_.zeroize_secrets();
    update_.release();
    Session* session = session_;
    printf("[ui] login: forget done -> SetupScreen\n");
    // set_screen deletes 'this' -- no member access after this point
    App::instance().set_screen(new SetupScreen(session));
}

void UnlockScreen::handle_input(u32 kDown, touchPosition touch) {
    if (logging_in_) return;
    if (update_.handle_wizard_input(kDown, &wizard_, "login", !forget_confirm_)) return;
    if (forget_confirm_) {
        if (kDown & ws_key(WsAction::Confirm)) {
            forget_confirm_ = false;
            forget_server();  // deletes this screen
            return;
        }
        if (kDown & ws_key(WsAction::Cancel)) {
            printf("[ui] login: forget cancelled\n");
            forget_confirm_ = false;
        }
        return;
    }
    if (kDown & ws_key(WsAction::ForgetServer)) {
        if (update_.busy()) {
            printf("[ui] login: forget ignored: update in progress\n");
            return;
        }
        printf("[ui] login: forget requested\n");
        wizard_.clear_error();
        forget_confirm_ = true;
        return;
    }
    int result = wizard_.handle_input(kDown, touch);
    if (result == 2 || result == 3) {
        do_login();
    }
}

void UnlockScreen::poll() {
    update_.poll_into(&wizard_, logging_in_);
    if (!logging_in_ || !login_done_.load()) return;

    threadJoin(login_thread_, U64_MAX);
    threadFree(login_thread_);
    login_thread_ = NULL;
    logging_in_ = false;
    wizard_.set_status("");

    if (login_rc_ != 0) {
        wizard_.set_error(login_failed_message(login_rc_));
        return;
    }

    session_->dav.server_url = session_->config.server_url;
    session_->dav.user       = session_->config.username;
    session_->dav.pass       = wizard_.value(FIELD_PASSWORD);
    persist_session(session_->dav.pass);
    wizard_.zeroize_secrets();
    update_.release();

    // set_screen deletes 'this' — no member access after this point
    // list_titles runs off the render thread inside LoadingScreen
    App::instance().set_screen(new LoadingScreen(session_, false));
}
