#include "list_picker_activity.h"
#include "keymap_switch.h"
#include "pane_menu.h"
#include "kit/shell_frame.h"
#include "kit/ws_views.h"
#include <cstdio>

static constexpr float PICKER_W   = 760.0f;
static constexpr float PICKER_TOP = 32.0f;

ListPickerActivity::ListPickerActivity(std::string title, std::string heading, std::vector<Row> rows,
                                       bool cancellable, std::function<void(size_t)> on_pick)
    : title_(std::move(title)), heading_(std::move(heading)), rows_(std::move(rows)),
      cancellable_(cancellable), on_pick_(std::move(on_pick)) {
    printf("[ui] picker '%s': %zu row(s), cancellable=%d\n", title_.c_str(), rows_.size(),
           cancellable_ ? 1 : 0);
}

ListPickerActivity::~ListPickerActivity() {
    printf("[ui] picker '%s': destroyed\n", title_.c_str());
}

brls::View* ListPickerActivity::createContentView() {
    auto* frame = new ShellFrame(title_);
    auto* col = new brls::Box(brls::Axis::COLUMN);
    col->setAlignItems(brls::AlignItems::CENTER);
    col->setPaddingTop(PICKER_TOP);

    brls::Label* heading = ws_make_text(heading_, WS_DIALOG_DETAIL_SIZE, WS_C_MUTED);
    heading->setWidth(PICKER_W);
    heading->setMarginBottom(16.0f);
    col->addView(heading);

    MenuList* list = ws_add_scroll_menu(col, PICKER_W);
    for (size_t i = 0; i < rows_.size(); i++) {
        list->addRow(rows_[i].title, rows_[i].detail, [this, i] {
            printf("[ui] picker '%s': row %zu picked\n", title_.c_str(), i);
            if (on_pick_) on_pick_(i);
        });
    }
    frame->setContent(col);
    if (cancellable_)
        frame->setGuide(ws_hint_bar({WsAction::Select, WsAction::Back, WsAction::Quit}));
    else
        frame->setGuide(ws_hint_bar({WsAction::Select, WsAction::Quit}));
    return frame;
}

void ListPickerActivity::onContentAvailable() {
    if (!cancellable_) return;
    registerAction(ws_label(WsAction::Back), ws_brls(WsAction::Back), [this](brls::View*) {
        printf("[ui] picker '%s': cancelled\n", title_.c_str());
        brls::Application::popActivity();
        return true;
    });
}
