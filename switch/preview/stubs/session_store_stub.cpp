#include "session_store.h"

void session_store_set_device_key_fn(DeviceKeyFn) {}
bool session_store_save(const std::string&) { return true; }
bool session_store_load(std::string& pass_out) {
    pass_out.clear();
    return false;
}
bool session_store_exists() { return false; }
void session_store_clear() {}
bool persist_session(const std::string&) { return true; }
void session_drop_login(std::string& dav_user, std::string& dav_pass) {
    dav_user.clear();
    dav_pass.clear();
}
