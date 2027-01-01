#include "setup_screen.h"
#include "loading_screen.h"
#include "app.h"
#include "theme.h"
#include "widgets.h"
#include "worker_thread.h"
#include "session_store.h"
#include "keymap_3ds.h"
#include <cstdio>

std::vector<WizardStepDef> SetupScreen::make_steps() const {
    std::vector<WizardStepDef> steps;

    WizardStepDef welcome;
    welcome.title = setup_welcome_title();
    welcome.hint  = setup_welcome_hint(ws_glyph(ws_button(WsAction::WizardNext)));
    steps.push_back(welcome);

    WizardStepDef server;
    server.title = "Server URL";
    WizardFieldDef sf; sf.value_index=FIELD_SERVER; sf.label="Server URL"; sf.is_secret=false;
    sf.placeholder="not set"; sf.hint="your Waystone server, e.g. https://dav.example.com";
    server.fields.push_back(sf);
    steps.push_back(server);

    WizardStepDef login;
    login.title = "WebDAV Login";
    WizardFieldDef uf; uf.value_index=FIELD_USERNAME; uf.label="WebDAV Username"; uf.is_secret=false;
    uf.placeholder="not set"; uf.hint="your WebDAV username";
    WizardFieldDef pf; pf.value_index=FIELD_PASSWORD; pf.label="WebDAV Password"; pf.is_secret=true;
    pf.placeholder="not set"; pf.hint="your WebDAV password (stored in RAM only)";
    login.fields.push_back(uf);
    login.fields.push_back(pf);
    steps.push_back(login);

    return steps;
}

struct SetupJobCtx {
    SetupScreen*   self;
    OwnedWebDavCfg dav;
    SetupJobCtx() : self(NULL) {}
};

SetupScreen::SetupScreen(Session* session)
    : session_(session),
      wizard_(make_steps(), NUM_VALUES),
      busy_(false), job_done_(false), job_thread_(NULL), login_rc_(-1), spinner_angle_(0.0f),
      hint_step_((size_t)-1) {
    wizard_.value(FIELD_SERVER)   = session->config.server_url;
    wizard_.value(FIELD_USERNAME) = session->config.username;
    setup_log_prefill(session->config.server_url, session->config.username);
    sync_footer_extras();
}

void SetupScreen::sync_footer_extras() {
    size_t step = wizard_.current_step();
    if (step == hint_step_) return;
    hint_step_ = step;
    wizard_.set_extra_hint_actions(setup_extra_actions(step));
}

SetupScreen::~SetupScreen() {
    if (busy_) {
        threadJoin(job_thread_, U64_MAX);
        threadFree(job_thread_);
        busy_ = false;
    }
    wizard_.zeroize_secrets();
}

void SetupScreen::draw_top(C3D_RenderTarget* target) {
    wizard_.draw_top(target, App::instance().text_buf(), "Setup");
    if (busy_)
        draw_spinner(App::instance().text_buf(), (float)SCREEN_TOP_W / 2.0f, 130.0f, spinner_angle_);
}

void SetupScreen::draw_bottom(C3D_RenderTarget* target) {
    if (!busy_ && update_.draw_banner(App::instance().text_buf())) return;  // input is ignored while busy
    sync_footer_extras();
    const char* finish_label = NULL;
    if (wizard_.is_last_step()) finish_label = setup_finish_label(busy_);
    wizard_.draw_bottom(target, App::instance().text_buf(), finish_label);
}

bool SetupScreen::validate_step(size_t step) {
    wizard_.clear_error();
    switch (step) {
        case STEP_SERVER:
            if (wizard_.value(FIELD_SERVER).empty()) {
                wizard_.set_error("Server URL is required");
                return false;
            }
            if (wizard_.value(FIELD_SERVER).rfind("http://", 0) != 0 &&
                wizard_.value(FIELD_SERVER).rfind("https://", 0) != 0) {
                wizard_.set_error("Server URL must start with http:// or https://");
                return false;
            }
            return true;
        case STEP_LOGIN:
            if (wizard_.value(FIELD_USERNAME).empty()) {
                wizard_.set_error("WebDAV Username is required");
                return false;
            }
            if (wizard_.value(FIELD_PASSWORD).empty()) {
                wizard_.set_error("WebDAV Password is required");
                return false;
            }
            return true;
        default:
            return true;
    }
}

void SetupScreen::job_thread_entry(void* arg) {
    SetupJobCtx* ctx = static_cast<SetupJobCtx*>(arg);
    SetupScreen* self = ctx->self;
    printf("[ui] setup worker: login check start\n");
    self->login_rc_ = webdav_check_login(ctx->dav.as_cfg());
    printf("[ui] setup worker: login check %s (rc=%d)\n", self->login_rc_ == 0 ? "ok" : "FAILED",
           self->login_rc_);
    self->job_done_.store(true);
    delete ctx;  // ~OwnedWebDavCfg wipes the password copy
}

void SetupScreen::start_login_check() {
    if (busy_) return;
    SetupJobCtx* ctx = new SetupJobCtx();
    ctx->self           = this;
    ctx->dav.server_url = wizard_.value(FIELD_SERVER);
    ctx->dav.user       = wizard_.value(FIELD_USERNAME);
    ctx->dav.pass       = wizard_.value(FIELD_PASSWORD);

    printf("[ui] setup: checking login\n");
    wizard_.set_status(setup_work_status());
    job_done_.store(false);
    login_rc_ = -1;
    busy_ = true;
    job_thread_ = start_worker_thread(job_thread_entry, ctx);
    if (!job_thread_) {
        printf("[ui] setup: worker thread create FAILED\n");
        delete ctx;
        busy_ = false;
        wizard_.set_error("Failed to create worker thread");
        wizard_.set_status("");
    }
}

void SetupScreen::handle_input(u32 kDown, touchPosition touch) {
    if (busy_) return;
    if (update_.handle_wizard_input(kDown, &wizard_, "setup",
                                    setup_step_offers_updates(wizard_.current_step()))) return;
    int result = wizard_.handle_input(kDown, touch);
    if (result == 2 || (result == 3 && wizard_.is_last_step())) {
        if (validate_step(wizard_.current_step())) start_login_check();
    } else if (result == 3) {
        if (validate_step(wizard_.current_step())) wizard_.go_next();
    } else if (result == 4) {
        wizard_.go_back();
    }
}

void SetupScreen::on_login_checked() {
    if (login_rc_ != 0) {
        printf("[ui] setup: login check failed (rc=%d) -- staying on login step\n", login_rc_);
        wizard_.set_error(setup_probe_error(login_rc_));
        return;
    }
    session_->config.server_url = wizard_.value(FIELD_SERVER);
    session_->config.username   = wizard_.value(FIELD_USERNAME);
    session_->dav.user          = wizard_.value(FIELD_USERNAME);
    // Setup always ends with the user step: a user chosen for an earlier server is dropped.
    session_->config.user_slug.clear();
    session_->config.user_name.clear();
    session_->dav.pass          = wizard_.value(FIELD_PASSWORD);
    persist_setup_login(session_->config, session_->config_path.c_str(), session_->dav.pass);
    wizard_.zeroize_secrets();

    printf("[ui] setup: login ok -> user step (LoadingScreen routes to the user picker)\n");
    update_.release();
    // set_screen deletes 'this' — no member access after this point
    App::instance().set_screen(new LoadingScreen(session_, false));
}

void SetupScreen::poll() {
    update_.poll_into(&wizard_, busy_);
    if (busy_) spinner_angle_ += 0.05f;
    if (!busy_ || !job_done_.load()) return;

    threadJoin(job_thread_, U64_MAX);
    threadFree(job_thread_);
    job_thread_ = NULL;
    busy_ = false;
    wizard_.set_status("");
    on_login_checked();
}
