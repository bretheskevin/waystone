#include "loading_screen.h"
#include "title_list_screen.h"
#include "unlock_screen.h"
#include "user_picker_screen.h"
#include "app.h"
#include "theme.h"
#include "widgets.h"
#include "worker_thread.h"
#include <cstdio>

#include "session_store.h"

LoadingScreen::LoadingScreen(Session* session, bool auto_login)
    : session_(session), auto_login_(auto_login),
      worker_thread_(0), worker_started_(false), frame_ready_(false),
      handled_(false), spinner_angle_(0.0f)
{
    // Worker is spawned lazily in poll() — only after at least one frame has
    // rendered — so the spinner is guaranteed visible before the heavy/crash-prone
    // session restore + PROPFIND + per-title probe work begins. If that work faults
    // (a fault on any thread kills the whole app on 3DS), the loading visual has
    // already shown and the [titles]/[net] logs have started streaming.
    printf("[loading] screen created (auto_login=%d) — worker deferred to first frame\n",
           auto_login_ ? 1 : 0);
}

LoadingScreen::~LoadingScreen() {
    if (worker_thread_) {
        threadJoin(worker_thread_, U64_MAX);
        threadFree(worker_thread_);
    }
}

void LoadingScreen::worker_entry(void* arg) {
    LoadingScreen* self = static_cast<LoadingScreen*>(arg);
    printf("[loading] worker_entry: start\n");

    if (self->auto_login_) {
        printf("[session] auto log-in: loading session.bin...\n");
        std::string webdav_pass;
        if (!session_store_load(webdav_pass)) {
            printf("[session] auto log-in: session.bin unusable\n");
            self->ctx_.result.success = false;
            self->ctx_.result.error   = "session expired";
            self->ctx_.done.store(true);
            return;
        }
        self->session_->dav.user       = self->session_->config.username;
        self->session_->dav.pass       = webdav_pass;
        zeroize_string(webdav_pass);
        printf("[session] auto log-in: session restored\n");
    }

    Session* session = self->session_;
    if (session->config.user_slug.empty()) {
        printf("[session] no Waystone user chosen -> user picker\n");
        self->ctx_.result.success    = true;
        self->ctx_.result.needs_user = true;
        self->ctx_.done.store(true);
        return;
    }
    if (!apply_session_user(session)) {
        self->ctx_.result.success = false;
        self->ctx_.result.error   = "Could not build the address of your saves";
        self->ctx_.done.store(true);
        return;
    }
    if (!ensure_user_space(session_root_cfg(session), session->config.user_slug))
        printf("[session] ensure_user_space users/%s failed (not fatal, sync creates it)\n",
               session->config.user_slug.c_str());

    {
        WebDavCfg dav = self->session_->dav.as_cfg();
        printf("[titles] listing titles...\n");
        self->ctx_.result.titles = list_titles(dav);
    }
    printf("[titles] done: %zu titles\n", self->ctx_.result.titles.size());
    self->ctx_.result.success = true;
    self->ctx_.done.store(true);
}

void LoadingScreen::draw_top(C3D_RenderTarget* /*target*/) {
    C2D_TextBuf buf = App::instance().text_buf();
    draw_spinner(buf, SCREEN_TOP_W / 2.0f, 110.0f, spinner_angle_);
}

void LoadingScreen::draw_bottom(C3D_RenderTarget* /*target*/) {
    draw_footer_hint(App::instance().text_buf(), "Please wait...");
}

void LoadingScreen::handle_input(u32 /*kDown*/, touchPosition /*touch*/) {}

void LoadingScreen::poll() {
    spinner_angle_ += 0.05f;

    // Defer the worker until one frame has rendered: the first poll() only arms
    // frame_ready_ and returns, so the loop draws a spinner frame before we spawn.
    if (!worker_started_) {
        if (!frame_ready_) {
            frame_ready_ = true;
            return;
        }
        printf("[loading] first frame rendered — spawning worker\n");
        worker_thread_ = start_worker_thread(worker_entry, this);
        if (!worker_thread_) {
            printf("[loading] FATAL: start_worker_thread failed\n");
            ctx_.result.success = false;
            ctx_.result.error   = "worker thread create failed";
            ctx_.done.store(true);
        }
        worker_started_ = true;
        return;
    }

    if (!handled_ && ctx_.done.load()) {
        on_done();
    }
}

void LoadingScreen::on_done() {
    handled_ = true;
    if (worker_thread_) {
        threadJoin(worker_thread_, U64_MAX);
        threadFree(worker_thread_);
        worker_thread_ = 0;
    }

    if (ctx_.result.success && ctx_.result.needs_user) {
        printf("[loading] no user -> UserPickerScreen\n");
        // set_screen deletes 'this' — no member access after this point
        App::instance().set_screen(new UserPickerScreen(session_, false));
        return;
    }
    if (ctx_.result.success) {
        // set_screen deletes 'this' — no member access after this point
        App::instance().set_screen(
            new TitleListScreen(session_, ctx_.result.titles));
        return;
    }

    // Failure path
    printf("[loading] worker failed: %s\n", ctx_.result.error.c_str());
    if (auto_login_) {
        session_store_clear();
        printf("[loading] auto log-in failed -> log-in screen\n");
        App::instance().set_screen(new UnlockScreen(session_));
    } else {
        App::instance().pop_screen();
    }
}
