#include "setup_activity.h"
#include "loading_activity.h"
#include "session_store.h"
#include "keymap_switch.h"
#include <borealis.hpp>
#include <cstdio>

SetupActivity::SetupActivity(Session* session)
    : WizardActivity(NUM_VALUES), session_(session) {
    values_[FIELD_SERVER]   = session->config.server_url;
    values_[FIELD_USERNAME] = session->config.username;
    setup_log_prefill(values_[FIELD_SERVER], values_[FIELD_USERNAME]);
}

SetupActivity::~SetupActivity() {
    poll_fn_ = nullptr;
    if (worker_.joinable()) worker_.join();
}

std::vector<WizardStepDef> SetupActivity::get_steps() const {
    return {
        {setup_welcome_title(), setup_welcome_hint(ws_glyph(ws_button(WsAction::WizardNext))), {}},
        {"Server URL",          "",                          {
            {FIELD_SERVER, "Server URL", false, "not set",
             "your Waystone server, e.g. https://dav.example.com"},
        }},
        {"WebDAV Login",        "",                          {
            {FIELD_USERNAME, "WebDAV Username", false, "not set", "your WebDAV username"},
            {FIELD_PASSWORD, "WebDAV Password", true,  "not set",
             "your WebDAV password (stored in RAM only)"},
        }},
    };
}

std::string SetupActivity::finish_label() const { return setup_finish_label(busy_); }

std::string SetupActivity::wizard_title() const { return "Waystone Setup"; }

bool SetupActivity::validate_step(size_t step) {
    error_.clear();
    switch (step) {
        case STEP_SERVER:
            if (values_[FIELD_SERVER].empty()) {
                error_ = "Server URL is required";
                return false;
            }
            if (values_[FIELD_SERVER].rfind("http://", 0) != 0 &&
                values_[FIELD_SERVER].rfind("https://", 0) != 0) {
                error_ = "Server URL must start with http:// or https://";
                return false;
            }
            return true;
        case STEP_LOGIN:
            if (values_[FIELD_USERNAME].empty()) {
                error_ = "WebDAV Username is required";
                return false;
            }
            if (values_[FIELD_PASSWORD].empty()) {
                error_ = "WebDAV Password is required";
                return false;
            }
            return true;
        default:
            return true;
    }
}

void SetupActivity::on_finish() { start_setup(); }

std::vector<WsAction> SetupActivity::extra_hint_actions() const {
    return setup_extra_actions(current_step_);
}

void SetupActivity::register_extra_actions() {
    register_update_check(&update_, "setup", [this] { return setup_step_offers_updates(current_step_) && !busy_; });
}

void SetupActivity::start_setup() {
    if (busy_) return;
    if (worker_.joinable()) worker_.join();
    printf("[ui] setup: checking login\n");
    busy_    = true;
    status_  = setup_work_status();
    worker_done_.store(false);
    worker_ = std::thread([this] {
        WebDavCfg cfg{values_[FIELD_SERVER].c_str(), values_[FIELD_USERNAME].c_str(),
                      values_[FIELD_PASSWORD].c_str()};
        login_rc_ = webdav_check_login(cfg);
        worker_done_.store(true);
    });
    // The pump copies poll_fn_ before calling it, so clearing it here is safe.
    poll_fn_ = [this] {
        if (!worker_done_.load()) return;
        poll_fn_ = nullptr;
        if (worker_.joinable()) worker_.join();
        busy_ = false;
        status_.clear();
        on_setup_done();
    };
    schedule_refresh();
}

void SetupActivity::on_setup_done() {
    if (login_rc_ != 0) {
        printf("[ui] setup: login check failed (rc=%d) - staying on login step\n", login_rc_);
        error_ = setup_probe_error(login_rc_ > 0 ? login_rc_ : -1);
        schedule_refresh();
        return;
    }
    printf("[ui] setup: login ok -> saving config + session, dashboard\n");
    session_->config.server_url = values_[FIELD_SERVER];
    session_->config.username   = values_[FIELD_USERNAME];
    session_->dav.server_url    = values_[FIELD_SERVER];
    session_->dav.user          = values_[FIELD_USERNAME];
    session_->dav.pass          = values_[FIELD_PASSWORD];  // copy: zeroize_secrets wipes the source
    zeroize_secrets();

    bool cfg_ok = wsconfig_save(session_->config, session_->config_path.c_str());
    printf("[ui] setup: config.json save %s\n", cfg_ok ? "ok" : "FAILED");
    persist_session(session_->dav.pass);
    push_dashboard(session_);
}
