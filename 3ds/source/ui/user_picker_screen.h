#pragma once
#include "list_screen.h"
#include "session.h"
#include "users.h"
#include "webdav_cfg_copy.h"
#include <3ds.h>
#include <atomic>
#include <string>
#include <vector>

// Worker-visible state of one users/ request (list or create), owned by the screen.
struct UserPickerJob {
    WebDavCfgCopy       root;
    bool                create;     // false = list_users, true = create_user(name)
    std::string         name;
    bool                ok;
    std::vector<WsUser> users;      // list result
    WsUser              created;    // create result
    std::atomic<bool>   done;
    UserPickerJob() : create(false), ok(false), done(false) {}
private:
    UserPickerJob(const UserPickerJob&);
    UserPickerJob& operator=(const UserPickerJob&);
};

// Chooses the Waystone user this 3DS syncs (users/<slug> on the server): the server's users plus
// "New user". The choice is saved in config.json (user_slug/user_name), then LoadingScreen opens
// that user's title list. Shown after setup's login step, at boot when no user is chosen
// (cancellable = false), and from Settings > User (cancellable: B returns to Settings).
class UserPickerScreen : public ListScreen {
public:
    UserPickerScreen(Session* session, bool cancellable);
    ~UserPickerScreen();
    void poll();

protected:
    const char* screen_title() { return "Waystone user"; }
    std::string subtitle();
    size_t      item_count();
    void        draw_row(C2D_TextBuf buf, size_t i, float x, float y, float w, float h, bool focused);
    void        draw_detail(C2D_TextBuf buf, float area_y, float area_h);
    std::vector<Action> actions();
    void        on_action(int id);
    bool        has_back() const { return cancellable_ && !busy_; }
    void        on_back();

private:
    enum { ACT_SELECT = 1, ACT_RETRY = 2 };

    Session*            session_;
    bool                cancellable_;
    bool                busy_;
    bool                started_;
    std::string         status_;
    std::vector<WsUser> users_;
    UserPickerJob       job_;
    Thread              thread_;

    void start_job(bool create, const std::string& name);
    void on_job_done();
    void pick(size_t i);    // may delete this screen
    void commit(const WsUser& user);  // deletes this screen
    static void job_entry(void* arg);

    UserPickerScreen(const UserPickerScreen&);
    UserPickerScreen& operator=(const UserPickerScreen&);
};
