#ifndef WAYSTONE_SETUP_MODEL_H
#define WAYSTONE_SETUP_MODEL_H
#include <cstdio>
#include <string>
#include <vector>
#include "keymap.h"

// Setup / log-in wizard text shared by the Switch and 3DS shells (plain ASCII: 3DS system font).

// `msg` + " (HTTP <status>)" when a status is known (>= 0).
inline std::string with_http_status(std::string msg, int http_status) {
    if (http_status >= 0) {
        char buf[24];
        snprintf(buf, sizeof buf, " (HTTP %d)", http_status);
        msg += buf;
    }
    return msg;
}

inline std::string setup_probe_error(int http_status) {
    return with_http_status("Can't reach the server - check the URL and login", http_status);
}

// Last setup step: verifies the login, then writes config.json + session.bin.
inline const char* setup_finish_label(bool busy) { return busy ? "Setting up..." : "Finish"; }
inline const char* setup_work_status() { return "Checking your login... please wait"; }

// Log-in screen (config has a server, no session.bin): only the WebDAV password.
inline const char* login_title() { return "Log in"; }
inline const char* login_finish_label() { return "Log in"; }
inline const char* login_password_hint() { return "Enter your WebDAV password"; }

inline std::string login_failed_message(int http_status) {
    return with_http_status("Login failed - check the server and your password", http_status);
}

inline const char* forget_server_title() { return "Forget this server?"; }
inline const char* forget_server_detail() {
    return "Deletes the saved login on this device. "
           "Saves on the server are not touched.";
}
inline const char* forget_server_confirm_label() { return "Forget"; }

// Setup pre-filled from config.json (e.g. after Forget server): logs presence only, never the URL.
inline void setup_log_prefill(const std::string& server_url, const std::string& username) {
    printf("[ui] setup: prefill server=%s user=%s\n", server_url.empty() ? "none" : "set",
           username.empty() ? "none" : "set");
}

// Pre-login footer extras: Log in always offers Forget server + Updates; Setup offers Updates on
// its welcome step only (the step that also accepts the CheckUpdates button).
inline std::vector<WsAction> login_extra_actions() {
    return {WsAction::ForgetServer, WsAction::CheckUpdates};
}
inline bool setup_step_offers_updates(size_t step) { return step == 0; }
inline std::vector<WsAction> setup_extra_actions(size_t step) {
    return setup_step_offers_updates(step) ? std::vector<WsAction>{WsAction::CheckUpdates}
                                           : std::vector<WsAction>();
}

inline const char* setup_welcome_title() { return "Welcome to Waystone"; }
inline std::string setup_welcome_hint(const char* next_glyph) {
    return std::string("Press ") + next_glyph + " to begin setup";
}

#endif
