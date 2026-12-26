// Host-only test for publishing the title index (FFI + WebDAV stubbed).
// Build (from repo root):
//   g++ -std=c++11 -fno-exceptions -fno-rtti -Wall -Wextra -I shell-common -I ffi/include \
//     shell-common/tests/test_title_index_publish.cpp shell-common/title_index_publish.cpp \
//     -o /tmp/test_title_index_publish && /tmp/test_title_index_publish
#include "title_index_publish.h"
#include <cassert>
#include <cstdio>
#include <cstdlib>
#include <cstring>

struct Vault;
extern "C" {
#include "waystone.h"
}

static bool g_path_fail = false, g_encode_fail = false;
static int g_mkdir_rc = 0, g_put_rc = 0;
static int g_puts = 0, g_mkdirs = 0, g_live_allocs = 0;
static std::string g_mkdir_path, g_put_path, g_put_body, g_encode_device, g_encode_lines;

static char* dup_c(const std::string& s) {
    char* p = (char*)malloc(s.size() + 1);
    memcpy(p, s.c_str(), s.size() + 1);
    g_live_allocs++;
    return p;
}

extern "C" {
char* ws_title_index_path(const WsVault*, const char* system, const char* device_id) {
    if (g_path_fail) return nullptr;
    return dup_c(std::string(system) + "/_titles/" + device_id + ".json");
}
struct WsBuf ws_title_index_encode(const WsVault*, const char* device_id, const char* lines) {
    WsBuf b;
    b.ptr = nullptr;
    b.len = 0;
    if (g_encode_fail) return b;
    g_encode_device = device_id;
    g_encode_lines = lines;
    std::string body = std::string("sealed:") + lines;
    b.ptr = (uint8_t*)dup_c(body);
    b.len = body.size();
    return b;
}
void ws_buf_free(struct WsBuf b) {
    if (!b.ptr) return;
    free(b.ptr);
    g_live_allocs--;
}
void ws_string_free(char* s) {
    if (!s) return;
    free(s);
    g_live_allocs--;
}
const char* ws_last_error(void) { return "stub error"; }
}

int webdav_mkdir_p(const WebDavCfg&, const char* path) {
    g_mkdirs++;
    g_mkdir_path = path;
    return g_mkdir_rc;
}
int webdav_put(const WebDavCfg&, const char* path, const uint8_t* data, size_t len,
               bool (*)(size_t, size_t, void*), void*) {
    g_puts++;
    g_put_path = path;
    g_put_body.assign((const char*)data, len);
    return g_put_rc;
}

typedef std::vector<std::pair<std::string, std::string> > Titles;

static Titles two_titles() {
    Titles t;
    t.push_back(std::make_pair(std::string("0100000000010000"), std::string("Super Mario Odyssey")));
    t.push_back(std::make_pair(std::string("01006A800016E000"), std::string("Smash")));
    return t;
}

static void reset_counters() {
    g_puts = g_mkdirs = 0;
    g_put_path.clear();
    g_put_body.clear();
}

int main() {
    const WsVault* vault = reinterpret_cast<const WsVault*>(0x1);
    WebDavCfg dav = {"http://x", "u", "p"};

    Titles messy;
    messy.push_back(std::make_pair(std::string("0100000000010000"), std::string("A\tB\r\nC")));
    assert(title_index_lines(messy) == "0100000000010000\tA B  C\n");
    assert(title_index_lines(Titles()) == "");
    assert(title_index_lines(two_titles()) ==
           "0100000000010000\tSuper Mario Odyssey\n01006A800016E000\tSmash\n");

    // Failures return <0, free everything, and never mark the index as published.
    g_path_fail = true;
    assert(publish_title_index(vault, dav, "switch", "dev1", two_titles()) < 0);
    assert(g_puts == 0 && g_live_allocs == 0);
    g_path_fail = false;

    g_mkdir_rc = -1;
    assert(publish_title_index(vault, dav, "switch", "dev1", two_titles()) < 0);
    assert(g_mkdirs == 1 && g_puts == 0 && g_live_allocs == 0);
    g_mkdir_rc = 0;
    reset_counters();

    g_encode_fail = true;
    assert(publish_title_index(vault, dav, "switch", "dev1", two_titles()) < 0);
    assert(g_puts == 0 && g_live_allocs == 0);
    g_encode_fail = false;
    reset_counters();

    g_put_rc = 500;
    assert(publish_title_index(vault, dav, "switch", "dev1", two_titles()) < 0);
    assert(g_puts == 1 && g_live_allocs == 0);
    g_put_rc = 0;
    reset_counters();

    // Success: mkdir the parent, encode the TSV for the device, PUT the sealed bytes at the path.
    assert(publish_title_index(vault, dav, "switch", "dev1", two_titles()) == 0);
    assert(g_mkdir_path == "switch/_titles");
    assert(g_encode_device == "dev1");
    assert(g_encode_lines == title_index_lines(two_titles()));
    assert(g_put_path == "switch/_titles/dev1.json");
    assert(g_put_body == "sealed:" + title_index_lines(two_titles()));
    assert(g_puts == 1 && g_live_allocs == 0);

    // Unchanged list: skipped, nothing sent.
    reset_counters();
    assert(publish_title_index(vault, dav, "switch", "dev1", two_titles()) == 0);
    assert(g_puts == 0 && g_mkdirs == 0 && g_live_allocs == 0);

    // Changed list: republished.
    Titles three = two_titles();
    three.push_back(std::make_pair(std::string("0100F2C0115B6000"), std::string("Zelda")));
    assert(publish_title_index(vault, dav, "switch", "dev1", three) == 0);
    assert(g_puts == 1 && g_live_allocs == 0);

    printf("ALL PASSED\n");
    return 0;
}
