#pragma once
#include <borealis.hpp>
#include <functional>
#include <string>
#include <vector>

class ShellFrame;

// Full-screen list of choices (dashboard look): A on a row calls on_pick(index) from the row's
// action, which may push activities or popActivity but must not rebuild this list. B pops the
// activity only when `cancellable` (the boot user choice has no way back).
class ListPickerActivity : public brls::Activity {
  public:
    struct Row {
        std::string title;
        std::string detail;
    };

    ListPickerActivity(std::string title, std::string heading, std::vector<Row> rows,
                       bool cancellable, std::function<void(size_t)> on_pick);
    ~ListPickerActivity() override;

    brls::View* createContentView() override;
    void onContentAvailable() override;

  private:
    std::string title_;
    std::string heading_;
    std::vector<Row> rows_;
    bool cancellable_;
    std::function<void(size_t)> on_pick_;
};
