#pragma once
#include <atomic>
#include <borealis.hpp>
#include <functional>
#include <string>
#include <thread>
#include <vector>
#include "session.h"
#include "saves.h"  // TitleInfo

// A loading screen with an animated spinner that runs heavy work on a
// background thread and pushes the dashboard when done.
//
// Usage (log in):   new LoadingActivity(session, [session, pwd]() -> LoadResult { ... })
// Usage (session.bin auto log-in): new LoadingActivity(session, worker, on_failure)
//
// The worker_fn runs OFF the render thread. The LoadingActivity polls
// completion via RefreshPump (16ms) and pushes the dashboard from the
// main thread's poll callback.
class LoadingActivity : public brls::Activity {
public:
    struct LoadResult {
        bool success = false;
        std::string error;
        std::vector<TitleInfo> titles;  // populated by worker on success
        // success but session->uid has no Waystone user yet: the user picker opens with `users`.
        bool needs_user = false;
        std::vector<WsUser> users;
    };

    // worker: runs on a background thread; must not touch borealis.
    // on_failure: optional callback when the worker fails (e.g., fall through to the log-in screen).
    //             Called on the render thread from the poll callback.
    LoadingActivity(Session* session,
                    std::function<LoadResult()> worker,
                    std::function<void(const std::string& error)> on_failure = nullptr);
    ~LoadingActivity() override;

    brls::View* createContentView() override;
    void onContentAvailable() override;

private:
    Session* session_;
    std::function<LoadResult()> worker_fn_;
    std::function<void(const std::string&)> on_failure_;

    // UI elements
    brls::Box*   spinner_box_   = nullptr;
    brls::Label* status_label_  = nullptr;

    // Worker thread + poll machinery
    std::thread          worker_thread_;
    std::atomic<bool>    done_{false};
    bool                 handled_ = false;  // main-thread-only: true once on_worker_done ran
    LoadResult           result_;

    // RefreshPump: polls done_ flag and spinner animation on the main thread.
    // SAFETY: run() must NEVER delete the pump or popActivity (UAF).
    // pushActivity is safe (adds on top, does not destroy this activity).
    class RefreshPump : public brls::RepeatingTask {
    public:
        explicit RefreshPump(LoadingActivity* owner)
            : brls::RepeatingTask(16), owner_(owner) {}
        void run() override;
    private:
        LoadingActivity* owner_;
    };
    RefreshPump* pump_ = nullptr;

    // Spinner animation state
    float spinner_angle_ = 0.0f;
    void update_spinner();
    void on_worker_done();
    void push_dashboard_deferred();
    void show_error_ui(const std::string& error);

};

// Worker thread, after a successful setup / log-in / session restore: lists the titles of
// session->uid. session->dav must be populated.
std::vector<TitleInfo> load_titles_after_sign_in(Session* session);

// Worker thread, once the login is known good: session->uid's Waystone user (accounts.tsv) ->
// open_session_as. An unmapped account clears the sync URL and returns needs_user with the
// server's users (error when they cannot be listed).
LoadingActivity::LoadResult open_user_session(Session* session);

// Worker thread: the session syncs as `user` (sync URL), ensure_user_space (failure logged, not
// fatal), title list. Used directly once a user is picked, so a failed accounts.tsv write still
// opens the picked user's session (asked again at the next boot).
LoadingActivity::LoadResult open_session_as(Session* session, const WsUser& user);

// After setup: run open_user_session on a LoadingActivity, then push the dashboard (or the
// user picker).
void push_dashboard(Session* session);
