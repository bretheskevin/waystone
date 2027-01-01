#include "loading_activity.h"
#include "sync_controller.h"
#include "title_list_activity.h"
#include "keymap_switch.h"
#include "user_session.h"
#include <cstdio>
#include <cmath>

extern "C" {
#include "waystone.h"
}

LoadingActivity::LoadingActivity(Session* session,
                                 std::function<LoadResult()> worker,
                                 std::function<void(const std::string&)> on_failure)
    : session_(session), worker_fn_(std::move(worker)), on_failure_(std::move(on_failure)) {}

LoadingActivity::~LoadingActivity() {
    // Safe to stop/delete pump here: destructor runs outside of run().
    if (pump_) { pump_->stop(); delete pump_; pump_ = nullptr; }
    if (worker_thread_.joinable()) worker_thread_.join();
}

brls::View* LoadingActivity::createContentView() {
    auto* frame = new brls::Box(brls::Axis::COLUMN);
    frame->setJustifyContent(brls::JustifyContent::CENTER);
    frame->setAlignItems(brls::AlignItems::CENTER);
    frame->setGrow(1.0f);

    // Spinner container: a fixed-size box with a rotating indicator
    spinner_box_ = new brls::Box(brls::Axis::ROW);
    spinner_box_->setWidth(80.0f);
    spinner_box_->setHeight(80.0f);
    spinner_box_->setAlignItems(brls::AlignItems::CENTER);
    spinner_box_->setJustifyContent(brls::JustifyContent::CENTER);
    spinner_box_->setMargins(0.0f, 0.0f, 20.0f, 0.0f);

    // Spinner visual: four dots arranged in a row, animated via opacity.
    // Note: brls::Rectangle::draw uses nvgRect (not nvgRoundedRect) in this
    // borealis fork, so setCornerRadius is a no-op visually (dots are square).
    // The animation (opacity cycling) still works correctly.
    for (int i = 0; i < 4; i++) {
        auto* dot = new brls::Rectangle();
        dot->setWidth(12.0f);
        dot->setHeight(12.0f);
        dot->setCornerRadius(6.0f);  // no-op in this fork's Rectangle::draw
        float alpha = 1.0f - (static_cast<float>(i) * 0.25f);
        dot->setColor(nvgRGBAf(0.34f, 0.34f, 0.85f, alpha));
        dot->setMargins(4.0f, 4.0f, 4.0f, 4.0f);
        spinner_box_->addView(dot);
    }
    frame->addView(spinner_box_);

    status_label_ = new brls::Label();
    status_label_->setText("Loading\xe2\x80\xa6");
    status_label_->setFontSize(22.0f);
    status_label_->setTextColor(nvgRGB(0x71, 0x71, 0x7A));
    frame->addView(status_label_);

    return frame;
}

void LoadingActivity::onContentAvailable() {
    printf("[ui] LoadingActivity content available\n");
    pump_ = new RefreshPump(this);
    pump_->start();

    done_.store(false);
    printf("[ui] LoadingActivity worker thread start\n");
    worker_thread_ = std::thread([this]() {
        result_ = worker_fn_();
        printf("[ui] LoadingActivity worker done: %s\n", result_.success ? "ok" : result_.error.c_str());
        done_.store(true);
    });
}

void LoadingActivity::RefreshPump::run() {
    owner_->update_spinner();
    if (!owner_->handled_ && owner_->done_.load()) {
        owner_->on_worker_done();
    }
}

void LoadingActivity::update_spinner() {
    spinner_angle_ += 0.15f;
    if (spinner_angle_ > 6.28f) spinner_angle_ -= 6.28f;

    if (spinner_box_) {
        size_t count = spinner_box_->getChildren().size();
        for (size_t i = 0; i < count; i++) {
            float phase = spinner_angle_ + (static_cast<float>(i) * 1.57f);
            float alpha = 0.3f + 0.7f * ((std::sin(phase) + 1.0f) / 2.0f);
            auto* rect = static_cast<brls::Rectangle*>(spinner_box_->getChildren()[i]);
            if (rect) rect->setColor(nvgRGBAf(0.34f, 0.34f, 0.85f, alpha));
        }
    }
}

void LoadingActivity::on_worker_done() {
    handled_ = true;  // prevent re-entry from the pump

    if (worker_thread_.joinable()) worker_thread_.join();

    // SAFETY: we are inside RefreshPump::run(). NEVER delete the pump,
    // popActivity, or do anything that destroys this activity from here.
    // pushActivity is safe (adds on top, does not destroy us).
    // Pump cleanup happens in ~LoadingActivity().

    if (result_.success && result_.needs_user) {
        printf("[ui] LoadingActivity success, account has no user -> user picker\n");
        push_user_picker(session_, result_.users, false);
    } else if (result_.success) {
        printf("[ui] LoadingActivity success -> push_dashboard\n");
        push_dashboard_deferred();
    } else {
        if (on_failure_) {
            printf("[ui] LoadingActivity failure (on_failure cb) -> log-in screen\n");
            on_failure_(result_.error);
        } else {
            printf("[ui] LoadingActivity failure -> show_error_ui: %s\n", result_.error.c_str());
            show_error_ui(result_.error);
        }
    }
}

void LoadingActivity::show_error_ui(const std::string& error) {
    if (status_label_) {
        status_label_->setText(error);
        status_label_->setTextColor(nvgRGB(0xEF, 0x44, 0x44));
    }
    if (spinner_box_) spinner_box_->setVisibility(brls::Visibility::GONE);

    // B-button to go back (safe: action dispatch, not inside RepeatingTask)
    registerAction(ws_label(WsAction::Back), ws_brls(WsAction::Back), [](brls::View*) {
        printf("[ui] loading error: back\n");
        brls::Application::popActivity();
        return true;
    });
}

void LoadingActivity::push_dashboard_deferred() {
    auto* ctrl = new SyncController(session_->uid, session_->device_id,
                                    &session_->dav, std::move(result_.titles), &session_->config);
    brls::Application::pushActivity(new TitleListActivity(ctrl, session_));
}

std::vector<TitleInfo> load_titles_after_sign_in(Session* session) {
    printf("[saves] listing titles after sign-in\n");
    std::vector<TitleInfo> titles = list_titles(session->dav.as_cfg(), session->uid);
    printf("[saves] %zu title(s) listed after sign-in\n", titles.size());
    return titles;
}

LoadingActivity::LoadResult open_user_session(Session* session) {
    LoadingActivity::LoadResult r;
    session->account_name = account_nickname(session->uid);
    const WebDavCfg root = session_root_cfg(session);
    WsUser user;
    if (!lookup_account_user(session->uid, &user)) {
        printf("[session] no Waystone user for this account -> listing users for the picker\n");
        // Never leave the previous account's space as the sync URL (an account switch whose
        // user list fails returns to the dashboard, which syncs session->uid's saves).
        apply_session_user(session, WsUser());
        if (!list_users(root, &r.users)) {
            printf("[session] user list FAILED\n");
            r.error = "Could not list the Waystone users on the server";
            return r;
        }
        r.success    = true;
        r.needs_user = true;
        return r;
    }
    return open_session_as(session, user);
}

LoadingActivity::LoadResult open_session_as(Session* session, const WsUser& user) {
    LoadingActivity::LoadResult r;
    apply_session_user(session, user);
    if (session->dav.server_url.empty()) {
        r.error = USER_SPACE_URL_ERROR;
        return r;
    }
    prepare_user_space(session_root_cfg(session), user.slug);
    r.titles  = load_titles_after_sign_in(session);
    r.success = true;
    return r;
}

void push_dashboard(Session* session) {
    auto worker = [session]() { return open_user_session(session); };
    brls::Application::pushActivity(new LoadingActivity(session, worker));
}
