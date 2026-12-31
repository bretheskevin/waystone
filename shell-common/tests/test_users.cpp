// Host-only test for the per-user save spaces on the server (users/<slug>, WebDAV + FFI stubbed).
// Build (from repo root):
//   g++ -std=c++11 -fno-exceptions -fno-rtti -Wall -Wextra -I shell-common -I ffi/include \
//     shell-common/tests/test_users.cpp shell-common/users.cpp shell-common/sync_summary.cpp \
//     -o /tmp/test_users && /tmp/test_users
#include "users.h"
#include "fake_ffi_alloc.h"
#include <cassert>
#include <cstdio>
#include <map>
#include <string>
#include <vector>

static int g_propfind_rc = 0;
static std::string g_propfind_path;
static std::vector<std::string> g_hrefs;
static std::map<std::string, std::string> g_files;  // server path -> body
static std::vector<std::string> g_mkdirs;
static int g_mkdir_rc = 0;
static int g_put_calls = 0;
static int g_put_rc = 0;

static void reset() {
    g_propfind_rc = 0;
    g_propfind_path.clear();
    g_hrefs.clear();
    g_files.clear();
    g_mkdirs.clear();
    g_mkdir_rc = 0;
    g_put_calls = 0;
    g_put_rc = 0;
}

int webdav_propfind(const WebDavCfg&, const char* path, std::vector<std::string>* out) {
    g_propfind_path = path;
    *out = g_hrefs;
    return g_propfind_rc;
}
int webdav_get(const WebDavCfg&, const char* path, std::vector<uint8_t>* out,
               bool (*)(size_t, size_t, void*), void*) {
    std::map<std::string, std::string>::iterator it = g_files.find(path);
    out->clear();
    if (it == g_files.end()) return 1;
    out->assign(it->second.begin(), it->second.end());
    return 0;
}
int webdav_put_if_absent(const WebDavCfg&, const char* path, const uint8_t* data, size_t len) {
    g_put_calls++;
    if (g_put_rc != 0) return g_put_rc;
    g_files[path] = std::string(reinterpret_cast<const char*>(data), len);
    return 0;
}
int webdav_mkdir_p(const WebDavCfg&, const char* path) {
    g_mkdirs.push_back(path);
    return g_mkdir_rc;
}

static std::string trim(const std::string& s) {
    size_t a = s.find_first_not_of(' ');
    if (a == std::string::npos) return "";
    size_t b = s.find_last_not_of(' ');
    return s.substr(a, b - a + 1);
}

extern "C" {
char* ws_user_slug(const char* name) {
    std::string t = trim(name);
    if (t.empty()) return NULL;
    for (size_t i = 0; i < t.size(); i++) if (t[i] == ' ') t[i] = '_';
    return dup_c(t);
}
char* ws_user_base_url(const char* server_url, const char* slug) {
    std::string base = server_url;
    while (!base.empty() && base[base.size() - 1] == '/') base.erase(base.size() - 1);
    return dup_c(base + "/users/" + slug);
}
WsBuf ws_user_json(const char* name) {
    std::string j = std::string("{\"name\":\"") + trim(name) + "\"}";
    return dup_buf(reinterpret_cast<const uint8_t*>(j.data()), j.size());
}
char* ws_user_name_from_json(const uint8_t* ptr, uintptr_t len) {
    std::string j(reinterpret_cast<const char*>(ptr), len);
    const std::string key = "\"name\":\"";
    size_t a = j.find(key);
    if (a == std::string::npos) return NULL;
    a += key.size();
    size_t b = j.find('"', a);
    if (b == std::string::npos) return NULL;
    std::string name = trim(j.substr(a, b - a));
    return name.empty() ? NULL : dup_c(name);
}
}

static const WebDavCfg ROOT = {"https://dav.example.com/root", "u", "p"};

static void test_list_empty_listing() {
    reset();
    std::vector<WsUser> users;
    users.push_back(WsUser());
    assert(list_users(ROOT, &users));
    assert(users.empty());
    assert(g_propfind_path == "users");
    assert(g_live == 0);
    printf("test_list_empty_listing PASSED\n");
}

static void test_list_transport_error() {
    reset();
    g_propfind_rc = -1;
    std::vector<WsUser> users;
    assert(!list_users(ROOT, &users));
    assert(users.empty());
    printf("test_list_transport_error PASSED\n");
}

static void test_list_names_sorted_with_slug_fallback() {
    reset();
    g_hrefs.push_back("/root/users/");
    g_hrefs.push_back("/root/users/bob/");
    g_hrefs.push_back("/root/users/carl/");
    g_hrefs.push_back("https://dav.example.com/root/users/al/");
    g_files["users/bob/user.json"] = "{\"name\":\"bob\"}";
    g_files["users/al/user.json"]  = "{\"name\":\"Alice\"}";
    std::vector<WsUser> users;
    assert(list_users(ROOT, &users));
    assert(users.size() == 3);
    assert(users[0].slug == "al" && users[0].name == "Alice");
    assert(users[1].slug == "bob" && users[1].name == "bob");
    assert(users[2].slug == "carl" && users[2].name == "carl");  // folder without user.json
    assert(g_live == 0);
    printf("test_list_names_sorted_with_slug_fallback PASSED\n");
}

static void test_list_keeps_a_user_named_users_and_drops_duplicates() {
    reset();
    g_hrefs.push_back("/root/users/");
    g_hrefs.push_back("/root/users/users/");
    g_hrefs.push_back("/root/users/bob/");
    g_hrefs.push_back("/root/users/bob");
    std::vector<WsUser> users;
    assert(list_users(ROOT, &users));
    assert(users.size() == 2);
    assert(users[0].slug == "bob");
    assert(users[1].slug == "users" && users[1].name == "users");
    assert(g_live == 0);
    printf("test_list_keeps_a_user_named_users_and_drops_duplicates PASSED\n");
}

static void test_create_new_user() {
    reset();
    WsUser u;
    assert(create_user(ROOT, "  Bob Smith ", &u));
    assert(u.slug == "Bob_Smith" && u.name == "Bob Smith");
    assert(g_mkdirs.size() == 1 && g_mkdirs[0] == "users/Bob_Smith");
    assert(g_put_calls == 1);
    assert(g_files["users/Bob_Smith/user.json"] == "{\"name\":\"Bob Smith\"}");
    assert(g_live == 0);
    printf("test_create_new_user PASSED\n");
}

static void test_create_existing_user_keeps_stored_name() {
    reset();
    g_files["users/bob/user.json"] = "{\"name\":\"Bobby\"}";
    WsUser u;
    assert(create_user(ROOT, "bob", &u));
    assert(u.slug == "bob" && u.name == "Bobby");
    assert(g_put_calls == 0);
    assert(g_files["users/bob/user.json"] == "{\"name\":\"Bobby\"}");
    assert(g_live == 0);
    printf("test_create_existing_user_keeps_stored_name PASSED\n");
}

static void test_create_over_an_unreadable_user_json_keeps_the_typed_name() {
    reset();
    g_files["users/Bob_Smith/user.json"] = "garbage";
    WsUser u;
    assert(create_user(ROOT, " Bob Smith ", &u));
    assert(u.slug == "Bob_Smith" && u.name == "Bob Smith");
    assert(g_put_calls == 0);
    assert(g_live == 0);
    printf("test_create_over_an_unreadable_user_json_keeps_the_typed_name PASSED\n");
}

static void test_create_put_failure_leaves_out_untouched() {
    reset();
    g_put_rc = -1;
    WsUser u;
    u.slug = "keep";
    assert(!create_user(ROOT, "bob", &u));
    assert(u.slug == "keep");
    assert(g_live == 0);
    printf("test_create_put_failure_leaves_out_untouched PASSED\n");
}

static void test_create_blank_name_refused() {
    reset();
    WsUser u;
    assert(!create_user(ROOT, "   ", &u));
    assert(g_mkdirs.empty());
    assert(g_put_calls == 0);
    assert(g_live == 0);
    printf("test_create_blank_name_refused PASSED\n");
}

static void test_create_mkdir_failure() {
    reset();
    g_mkdir_rc = -1;
    WsUser u;
    assert(!create_user(ROOT, "bob", &u));
    assert(g_put_calls == 0);
    assert(g_live == 0);
    printf("test_create_mkdir_failure PASSED\n");
}

static void test_ensure_user_space() {
    reset();
    assert(ensure_user_space(ROOT, "bob"));
    assert(g_mkdirs.size() == 1 && g_mkdirs[0] == "users/bob");
    g_mkdir_rc = -1;
    assert(!ensure_user_space(ROOT, "bob"));
    assert(!ensure_user_space(ROOT, ""));
    assert(g_mkdirs.size() == 2);
    printf("test_ensure_user_space PASSED\n");
}

static void test_user_dav_url() {
    reset();
    assert(user_dav_url("https://dav.example.com/root/", "bob") ==
           "https://dav.example.com/root/users/bob");
    assert(user_dav_url("https://dav.example.com/root", "").empty());
    assert(g_live == 0);
    printf("test_user_dav_url PASSED\n");
}

static void test_session_sync_url() {
    reset();
    assert(session_sync_url("https://dav.example.com/root", "bob", "Bob") ==
           "https://dav.example.com/root/users/bob");
    assert(session_sync_url("https://dav.example.com/root", "", "").empty());
    assert(g_live == 0);
    printf("test_session_sync_url PASSED\n");
}

static void test_prepare_user_space_is_not_fatal() {
    reset();
    g_mkdir_rc = -1;
    prepare_user_space(ROOT, "bob");
    assert(g_mkdirs.size() == 1 && g_mkdirs[0] == "users/bob");
    printf("test_prepare_user_space_is_not_fatal PASSED\n");
}

int main() {
    test_list_empty_listing();
    test_list_transport_error();
    test_list_names_sorted_with_slug_fallback();
    test_list_keeps_a_user_named_users_and_drops_duplicates();
    test_create_new_user();
    test_create_existing_user_keeps_stored_name();
    test_create_over_an_unreadable_user_json_keeps_the_typed_name();
    test_create_put_failure_leaves_out_untouched();
    test_create_blank_name_refused();
    test_create_mkdir_failure();
    test_ensure_user_space();
    test_user_dav_url();
    test_session_sync_url();
    test_prepare_user_space_is_not_fatal();
    printf("All users tests PASSED\n");
    return 0;
}
