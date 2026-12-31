#pragma once
#include "screen.h"
#include "wizard.h"
#include "session.h"
#include "setup_model.h"
#include "update_flow.h"
#include <3ds.h>
#include <atomic>
#include <cstdint>
#include <vector>

// Welcome -> server URL -> WebDAV login. Finishing the login step checks the login on a worker
// thread, then writes config.json + session.bin; the user step (UserPickerScreen) follows, then
// the title list.
class SetupScreen : public Screen {
public:
    SetupScreen(Session* session);
    ~SetupScreen();
    void draw_top(C3D_RenderTarget* target);
    void draw_bottom(C3D_RenderTarget* target);
    void handle_input(u32 kDown, touchPosition touch);
    void poll();
private:
    Session* session_;
    Wizard wizard_;
    bool busy_; std::atomic<bool> job_done_; Thread job_thread_;
    int login_rc_;
    float spinner_angle_;
    UpdateFlow update_;
    size_t hint_step_;  // step the footer extras were last set for
    static const size_t FIELD_SERVER=0, FIELD_USERNAME=1, FIELD_PASSWORD=2, NUM_VALUES=3;
    static const size_t STEP_SERVER=1, STEP_LOGIN=2;
    std::vector<WizardStepDef> make_steps() const;
    void sync_footer_extras();
    bool validate_step(size_t step);
    void start_login_check();
    void on_login_checked();
    static void job_thread_entry(void* arg);
    SetupScreen(const SetupScreen&); SetupScreen& operator=(const SetupScreen&);
};
