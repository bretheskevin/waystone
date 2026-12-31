// Host-only test for the shared history listing + lazy hash fetch (plain-JSON heads, WebDAV stubbed).
// Build (from repo root):
//   g++ -std=c++11 -fno-exceptions -fno-rtti -Wall -Wextra -I shell-common -I ffi/include \
//     shell-common/tests/test_history_browse.cpp shell-common/history_browse.cpp \
//     shell-common/json.cpp -o /tmp/test_history_browse && /tmp/test_history_browse
#include "history_browse.h"
#include "json.h"
#include <cassert>
#include <cstdio>
#include <map>

static std::map<std::string, std::string> g_files;
static std::vector<std::string> g_hrefs;

int webdav_propfind(const WebDavCfg&, const char*, std::vector<std::string>* out) {
    *out = g_hrefs;
    return 0;
}
int webdav_get(const WebDavCfg&, const char* path, std::vector<uint8_t>* out,
               bool (*)(size_t, size_t, void*), void*) {
    std::map<std::string, std::string>::iterator it = g_files.find(path);
    if (it == g_files.end()) return 1;
    out->assign(it->second.begin(), it->second.end());
    return 0;
}

static void test_list_is_newest_first() {
    g_hrefs.clear();
    g_hrefs.push_back("sw/g/main/history/");
    g_hrefs.push_back("sw/g/main/history/20260101T000000Z-dev-a.json");
    g_hrefs.push_back("sw/g/main/history/20260301T000000Z-dev-b.json");
    g_hrefs.push_back("sw/g/main/history/notes.txt");
    WebDavCfg dav = {"http://x", "u", "p"};
    std::vector<HistoryEntry> e = list_history("sw/g/main", dav);
    assert(e.size() == 2);
    assert(e[0].timestamp == "20260301T000000Z" && e[0].device_id == "dev-b");
    assert(e[1].timestamp == "20260101T000000Z" && e[1].device_id == "dev-a");
    printf("test_list_is_newest_first PASSED\n");
}

static void test_fetch_hash_reads_plain_json_head() {
    HistoryEntry e;
    e.timestamp = "20260101T000000Z";
    e.get_path = "sw/g/main/history/20260101T000000Z-dev-a.json";
    g_files[e.get_path] = build_device_head_json("dev-a", "abc123", "2026-01-01T00:00:00Z");
    WebDavCfg dav = {"http://x", "u", "p"};
    assert(fetch_history_hash(e, dav) == "abc123");

    g_files[e.get_path] = "garbage";
    assert(fetch_history_hash(e, dav).empty());
    g_files.erase(e.get_path);
    assert(fetch_history_hash(e, dav).empty());
    printf("test_fetch_hash_reads_plain_json_head PASSED\n");
}

int main() {
    test_list_is_newest_first();
    test_fetch_hash_reads_plain_json_head();
    printf("ALL PASSED\n");
    return 0;
}
