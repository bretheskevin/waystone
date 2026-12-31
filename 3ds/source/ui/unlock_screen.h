#pragma once
#include "screen.h"
#include "wizard.h"
#include "session.h"
#include "update_flow.h"
#include <3ds.h>
#include <atomic>
#include <string>

// Log-in screen (config.json names a server, no session.bin): asks the WebDAV password only,
// checks it against the server on a worker thread, writes session.bin and loads the title list.
class UnlockScreen : public Screen {
public:
    explicit UnlockScreen(Session* session);
    ~UnlockScreen();
    void draw_top(C3D_RenderTarget* target);
    void draw_bottom(C3D_RenderTarget* target);
    void handle_input(u32 kDown, touchPosition touch);
    void poll();
private:
    Session*  session_;
    Wizard    wizard_;
    bool      logging_in_;
    std::atomic<bool> login_done_;
    Thread    login_thread_;
    int       login_rc_;
    UpdateFlow update_;
    bool       forget_confirm_;
    static const size_t FIELD_PASSWORD = 0, NUM_VALUES = 1;
    std::vector<WizardStepDef> make_steps() const;
    bool validate();
    void do_login();
    void forget_server();  // deletes this screen; caller must return
    static void login_thread_entry(void* arg);
    UnlockScreen(const UnlockScreen&);
    UnlockScreen& operator=(const UnlockScreen&);
};
