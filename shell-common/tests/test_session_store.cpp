// Host-only test for the auto-login session store (session.bin = the WebDAV password only).
// SESSION_STORE_PATH is the relative "sdmc:/waystone/session.bin" on the host, so the test runs
// from a temp dir that holds an "sdmc:" directory.
// Build (from repo root; on Linux link -lpthread -ldl -lm instead of -liconv -lSystem -lc -lm):
//   cargo build -p waystone-ffi
//   g++ -std=c++11 -fno-exceptions -fno-rtti -Wall -Wextra -I shell-common -I ffi/include \
//     shell-common/tests/test_session_store.cpp shell-common/session_store.cpp \
//     target/debug/libwaystone_ffi.a -liconv -lSystem -lc -lm \
//     -o /tmp/test_session_store && /tmp/test_session_store
#include "session_store.h"
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <string>
#include <sys/stat.h>
#include <unistd.h>
#include <vector>

namespace {

uint8_t g_device_byte = 1;

bool fake_device_key(uint8_t* out, size_t* len) {
    const uint8_t key[8] = {g_device_byte, 2, 3, 4, 5, 6, 7, 8};
    memcpy(out, key, sizeof key);
    *len = sizeof key;
    return true;
}

std::vector<uint8_t> read_file() {
    std::vector<uint8_t> out;
    FILE* f = fopen(SESSION_STORE_PATH, "rb");
    if (!f) return out;
    uint8_t buf[256];
    size_t n;
    while ((n = fread(buf, 1, sizeof buf, f)) > 0) out.insert(out.end(), buf, buf + n);
    fclose(f);
    return out;
}

void write_file(const std::vector<uint8_t>& bytes) {
    FILE* f = fopen(SESSION_STORE_PATH, "wb");
    assert(f);
    assert(fwrite(bytes.data(), 1, bytes.size(), f) == bytes.size());
    fclose(f);
}

bool contains(const std::vector<uint8_t>& hay, const std::string& needle) {
    for (size_t i = 0; i + needle.size() <= hay.size(); i++)
        if (memcmp(&hay[i], needle.data(), needle.size()) == 0) return true;
    return false;
}

void test_round_trip_password_only() {
    assert(persist_session("webdav-pw"));
    assert(session_store_exists());
    assert(!contains(read_file(), "webdav-pw"));   // obfuscated, never the plain password
    std::string pass;
    assert(session_store_load(pass));
    assert(pass == "webdav-pw");
    session_store_clear();
    assert(!session_store_exists());
    printf("test_round_trip_password_only PASSED\n");
}

void test_empty_and_long_passwords() {
    std::string pass = "x";
    assert(session_store_save(""));
    assert(session_store_load(pass) && pass.empty());
    std::string long_pw(300, 'p');
    assert(session_store_save(long_pw));
    assert(session_store_load(pass) && pass == long_pw);
    session_store_clear();
    printf("test_empty_and_long_passwords PASSED\n");
}

void test_missing_file_is_no_session() {
    session_store_clear();
    std::string pass = "stale";
    assert(!session_store_load(pass));
    assert(pass.empty());
    printf("test_missing_file_is_no_session PASSED\n");
}

void test_old_format_is_no_session() {
    // A session.bin of the older "WS01" format is not read any more.
    std::vector<uint8_t> old;
    const char magic[4] = {'W', 'S', '0', '1'};
    old.insert(old.end(), magic, magic + 4);
    const uint8_t len[4] = {40, 0, 0, 0};
    old.insert(old.end(), len, len + 4);
    old.insert(old.end(), 40, 0xAB);
    write_file(old);
    std::string pass = "stale";
    assert(!session_store_load(pass));
    assert(pass.empty());
    write_file(std::vector<uint8_t>(3, 0x00));
    assert(!session_store_load(pass));
    session_store_clear();
    printf("test_old_format_is_no_session PASSED\n");
}

void test_other_device_is_no_session() {
    assert(session_store_save("pw-of-device-1"));
    g_device_byte = 9;
    std::string pass = "stale";
    assert(!session_store_load(pass));
    assert(pass.empty());
    g_device_byte = 1;
    assert(session_store_load(pass) && pass == "pw-of-device-1");
    session_store_clear();
    printf("test_other_device_is_no_session PASSED\n");
}

void test_update_webdav_pass_persists() {
    std::string current = "old";
    std::string entered = "new-pw";
    assert(update_webdav_pass(current, entered));
    assert(current == "new-pw" && entered.empty());
    std::string pass;
    assert(session_store_load(pass) && pass == "new-pw");
    std::string none;
    assert(!update_webdav_pass(current, none));
    assert(current == "new-pw");
    session_store_clear();
    printf("test_update_webdav_pass_persists PASSED\n");
}

void test_drop_login_clears_everything() {
    assert(persist_session("pw"));
    assert(session_store_exists());
    std::string user = "alice";
    std::string pass = "pw";
    session_drop_login(user, pass);
    assert(user.empty() && pass.empty());
    assert(!session_store_exists());
    session_drop_login(user, pass);
    printf("test_drop_login_clears_everything PASSED\n");
}

} // namespace

int main() {
    char tmpl[] = "/tmp/ws_session_store_XXXXXX";
    assert(mkdtemp(tmpl));
    assert(chdir(tmpl) == 0);
    assert(mkdir("sdmc:", 0755) == 0);
    assert(mkdir("sdmc:/waystone", 0755) == 0);
    session_store_set_device_key_fn(fake_device_key);

    test_round_trip_password_only();
    test_empty_and_long_passwords();
    test_missing_file_is_no_session();
    test_old_format_is_no_session();
    test_other_device_is_no_session();
    test_update_webdav_pass_persists();
    test_drop_login_clears_everything();

    std::string cmd = std::string("rm -rf '") + tmpl + "'";
    assert(system(cmd.c_str()) == 0);
    printf("ALL session_store TESTS PASSED\n");
    return 0;
}
