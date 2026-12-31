#include "user_picker_screen.h"
#include "loading_screen.h"
#include "app.h"
#include "theme.h"
#include "widgets.h"
#include "swkbd_util.h"
#include "worker_thread.h"
#include <cstdio>

UserPickerScreen::UserPickerScreen(Session* session, bool cancellable)
    : session_(session), cancellable_(cancellable), busy_(false), started_(false), thread_(NULL) {
    printf("[ui] user picker created (cancellable=%d, current='%s')\n", cancellable ? 1 : 0,
           session->config.user_slug.c_str());
}

UserPickerScreen::~UserPickerScreen() {
    if (thread_) {
        threadJoin(thread_, U64_MAX);
        threadFree(thread_);
    }
}

void UserPickerScreen::job_entry(void* arg) {
    UserPickerScreen* self = static_cast<UserPickerScreen*>(arg);
    UserPickerJob& job = self->job_;
    WebDavCfg root = job.root.cfg();
    if (job.create) {
        printf("[user] worker: create '%s'\n", job.name.c_str());
        job.ok = create_user(root, job.name, &job.created);
    } else {
        printf("[user] worker: list users\n");
        job.ok = list_users(root, &job.users);
    }
    printf("[user] worker: %s %s\n", job.create ? "create" : "list", job.ok ? "ok" : "FAILED");
    job.done.store(true);
}

void UserPickerScreen::start_job(bool create, const std::string& name) {
    if (busy_) return;
    job_.root.assign(session_root_cfg(session_));
    job_.create = create;
    job_.name   = name;
    job_.ok     = false;
    job_.done.store(false);
    status_ = create ? "Creating the user..." : "Loading users...";
    busy_   = true;
    thread_ = start_worker_thread(job_entry, this);
    if (!thread_) {
        printf("[user] picker: worker thread create FAILED\n");
        busy_   = false;
        status_ = "Failed to create worker thread";
    }
}

void UserPickerScreen::poll() {
    if (!started_) {
        started_ = true;
        start_job(false, "");
        return;
    }
    if (!busy_ || !job_.done.load()) return;
    threadJoin(thread_, U64_MAX);
    threadFree(thread_);
    thread_ = NULL;
    busy_   = false;
    on_job_done();
}

void UserPickerScreen::on_job_done() {
    if (job_.create) {
        if (!job_.ok) {
            status_ = "Could not create the user";
            return;
        }
        WsUser created = job_.created;
        commit(created);  // deletes this screen
        return;
    }
    if (!job_.ok) {
        status_ = "Could not list the users (check the network)";
        return;
    }
    users_ = job_.users;
    status_.clear();
    cursor_ = 0;
    for (size_t i = 0; i < users_.size(); i++)
        if (users_[i].slug == session_->config.user_slug) cursor_ = i;
    printf("[ui] user picker: %zu user(s) shown\n", users_.size());
}

std::string UserPickerScreen::subtitle() {
    return session_->config.user_name.empty() ? "Whose saves does this 3DS sync?"
                                              : "Current: " + session_->config.user_name;
}

size_t UserPickerScreen::item_count() {
    if (busy_ || !started_ || (!job_.ok && !job_.create)) return 0;
    return users_.size() + 1;
}

void UserPickerScreen::draw_row(C2D_TextBuf buf, size_t i, float x, float y, float w, float h,
                                bool focused) {
    (void)w; (void)h; (void)focused;
    const bool is_new = i >= users_.size();
    const char* label = is_new ? "+ New user" : users_[i].name.c_str();
    draw_text(buf, x + (float)SP_MD, y + (float)SP_SM, 0.51f, TEXT_BASE,
              is_new ? CLR_ACCENT : CLR_TEXT, label);
}

void UserPickerScreen::draw_detail(C2D_TextBuf buf, float area_y, float area_h) {
    (void)area_h;
    const char* msg = !status_.empty() ? status_.c_str()
                    : "Each user has their own saves on the server.";
    draw_text_centered(buf, 0, area_y + 20.0f, 0.5f, TEXT_BASE, CLR_TEXT_HINT, msg,
                       (float)SCREEN_BOT_W);
}

std::vector<Action> UserPickerScreen::actions() {
    std::vector<Action> a;
    if (!busy_ && item_count() == 0) {
        a.push_back(make_action(WsAction::Retry, ACT_RETRY, true, ButtonStyle::PRIMARY));
    } else {
        a.push_back(make_action(WsAction::Select, ACT_SELECT, !busy_ && item_count() > 0,
                                ButtonStyle::PRIMARY));
    }
    return a;
}

void UserPickerScreen::on_action(int id) {
    if (busy_) return;
    if (id == ACT_RETRY) {
        printf("[ui] user picker: retry\n");
        start_job(false, "");
    } else if (id == ACT_SELECT && cursor_ < item_count()) {
        pick(cursor_);  // may delete this screen
    }
}

void UserPickerScreen::on_back() {
    printf("[ui] user picker: back (user unchanged)\n");
    App::instance().pop_screen();
}

void UserPickerScreen::pick(size_t i) {
    if (i < users_.size()) {
        WsUser chosen = users_[i];
        commit(chosen);  // deletes this screen
        return;
    }
    std::string name = swkbd_prompt("Name of the new Waystone user", false, "");
    if (name.empty()) {
        printf("[ui] user picker: new user cancelled (empty name)\n");
        return;
    }
    start_job(true, name);
}

void UserPickerScreen::commit(const WsUser& user) {
    printf("[ui] user picker: chose users/%s ('%s')\n", user.slug.c_str(), user.name.c_str());
    session_->config.user_slug = user.slug;
    session_->config.user_name = user.name;
    bool saved = wsconfig_save(session_->config, session_->config_path.c_str());
    printf("[user] user saved to config.json: %s\n", saved ? "ok" : "FAILED");
    // set_screen deletes 'this' -- no member access after this point
    App::instance().set_screen(new LoadingScreen(session_, false));
}
