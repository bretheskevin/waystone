// Host-only test for the console setup/login wizard text rules shared by Switch and 3DS.
// Build (from repo root):
//   g++ -std=c++11 -Wall -Wextra -I shell-common shell-common/tests/test_setup_model.cpp \
//     -o /tmp/test_setup_model && /tmp/test_setup_model
#include "setup_model.h"
#include <cassert>
#include <cstdio>
#include <cstring>

static void test_probe_error_without_status() {
    assert(setup_probe_error(-1) == "Can't reach the server - check the URL and login");
    printf("test_probe_error_without_status PASSED\n");
}

static void test_probe_error_with_status() {
    assert(setup_probe_error(401) == "Can't reach the server - check the URL and login (HTTP 401)");
    assert(setup_probe_error(0) == "Can't reach the server - check the URL and login (HTTP 0)");
    printf("test_probe_error_with_status PASSED\n");
}

static void test_finish_labels() {
    assert(strcmp(setup_finish_label(false), "Finish") == 0);
    assert(strcmp(setup_finish_label(true), "Setting up...") == 0);
    assert(strcmp(setup_work_status(), "Checking your login... please wait") == 0);
    printf("test_finish_labels PASSED\n");
}

static void test_login_text() {
    assert(strcmp(login_title(), "Log in") == 0);
    assert(strcmp(login_finish_label(), "Log in") == 0);
    assert(strcmp(login_password_hint(), "Enter your WebDAV password") == 0);
    assert(login_failed_message(-1) == "Login failed - check the server and your password");
    assert(login_failed_message(401) == "Login failed - check the server and your password (HTTP 401)");
    printf("test_login_text PASSED\n");
}

static void test_forget_server_text() {
    assert(strcmp(forget_server_title(), "Forget this server?") == 0);
    assert(strcmp(forget_server_detail(),
                  "Deletes the saved login on this device. "
                  "Saves on the server are not touched.") == 0);
    assert(strcmp(forget_server_confirm_label(), "Forget") == 0);
    printf("test_forget_server_text PASSED\n");
}

static void test_setup_welcome_text() {
    assert(strcmp(setup_welcome_title(), "Welcome to Waystone") == 0);
    assert(setup_welcome_hint("(R)") == "Press (R) to begin setup");
    assert(setup_welcome_hint("R:") == "Press R: to begin setup");
    setup_log_prefill("https://user:pw@dav.example", "alice");
    setup_log_prefill("", "");
    printf("test_setup_welcome_text PASSED\n");
}

static void test_prelogin_extra_actions() {
    std::vector<WsAction> login = login_extra_actions();
    assert(login.size() == 2);
    assert(login[0] == WsAction::ForgetServer && login[1] == WsAction::CheckUpdates);
    assert(setup_step_offers_updates(0));
    assert(!setup_step_offers_updates(1));
    std::vector<WsAction> welcome = setup_extra_actions(0);
    assert(welcome.size() == 1 && welcome[0] == WsAction::CheckUpdates);
    assert(setup_extra_actions(3).empty());
    printf("test_prelogin_extra_actions PASSED\n");
}

int main() {
    test_probe_error_without_status();
    test_probe_error_with_status();
    test_finish_labels();
    test_login_text();
    test_forget_server_text();
    test_setup_welcome_text();
    test_prelogin_extra_actions();
    printf("ALL setup_model TESTS PASSED\n");
    return 0;
}
