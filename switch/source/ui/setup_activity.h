#pragma once
#include "wizard_activity.h"
#include "setup_model.h"
#include "session.h"
#include "update_flow.h"
#include <atomic>
#include <functional>
#include <string>
#include <thread>
#include <vector>

// Welcome -> server URL -> WebDAV login. Finishing the login step checks the login against the
// server, then writes config.json + session.bin; the user picker follows for an account without
// a Waystone user (push_dashboard), then the title list.
class SetupActivity : public WizardActivity {
  public:
    explicit SetupActivity(Session* session);
    ~SetupActivity() override;

  protected:
    std::vector<WizardStepDef> get_steps()            const override;
    std::string                finish_label()          const override;
    std::string                wizard_title()          const override;
    bool                       validate_step(size_t step) override;
    void                       on_finish()                  override;
    void                       register_extra_actions()     override;
    bool                       nav_locked()            const override { return busy_; }
    std::vector<WsAction>      extra_hint_actions()    const override;

    // The login-check worker is running (main thread only).
    bool busy_ = false;

    static const size_t FIELD_SERVER   = 0;
    static const size_t FIELD_USERNAME = 1;
    static const size_t FIELD_PASSWORD = 2;
    static const size_t NUM_VALUES     = 3;
    static const size_t STEP_SERVER    = 1;
    static const size_t STEP_LOGIN     = 2;

  private:
    Session* session_;

    // Written by the worker, read on the main thread once worker_done_ is set. While busy_
    // the worker reads values_ directly (edits/navigation are locked), so no secret copies.
    int               login_rc_ = -1;
    std::atomic<bool> worker_done_{false};
    std::thread       worker_;

    UpdateFlow update_{status_sink(), "setup"};

    void start_setup();
    void on_setup_done();
};
