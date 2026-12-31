#pragma once
#include "wizard_activity.h"
#include "session.h"
#include "update_flow.h"
#include <memory>
#include <string>
#include <vector>

// Log-in screen (config.json names a server, no session.bin): asks the WebDAV password only,
// checks it against the server, writes session.bin and loads the title list.
class UnlockActivity : public WizardActivity {
  public:
    explicit UnlockActivity(Session* session);
    ~UnlockActivity() override;

  protected:
    std::vector<WizardStepDef> get_steps()                const override;
    std::string                finish_label()              const override;
    std::string                wizard_title()              const override;
    bool                       validate_step(size_t step)       override;
    void                       on_finish()                      override;
    void                       register_extra_actions()         override;
    std::vector<WsAction>      extra_hint_actions()       const override;

  private:
    Session* session_;

    static const size_t FIELD_PASSWORD = 0;
    static const size_t NUM_VALUES     = 1;

    bool forget_pending_ = false;
    bool forget_done_    = false;
    std::shared_ptr<bool> alive_ = std::make_shared<bool>(true);
    UpdateFlow update_{status_sink(), "unlock"};

    void do_login();
    void request_forget();
    void run_forget();
};
