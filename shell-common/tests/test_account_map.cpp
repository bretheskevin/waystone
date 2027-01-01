// Host-only test for the Switch account -> Waystone user map (sdmc:/waystone/accounts.tsv).
// Build (from repo root):
//   g++ -std=c++11 -fno-exceptions -fno-rtti -Wall -Wextra -I shell-common -I ffi/include \
//     shell-common/tests/test_account_map.cpp shell-common/account_map.cpp \
//     -o /tmp/test_account_map && /tmp/test_account_map
#include "account_map.h"
#include <cassert>
#include <cstdio>
#include <string>

static const char* PATH = "/tmp/waystone_test_accounts.tsv";
static const char* UID_A = "0123456789abcdef0123456789abcdef";
static const char* UID_B = "fedcba9876543210fedcba9876543210";

static WsUser user(const char* slug, const char* name) {
    WsUser u;
    u.slug = slug;
    u.name = name;
    return u;
}

static void write_file(const std::string& body) {
    FILE* f = fopen(PATH, "wb");
    assert(f);
    fwrite(body.data(), 1, body.size(), f);
    fclose(f);
}

static void test_uid_hex() {
    uint8_t uid[16];
    for (int i = 0; i < 16; i++) uid[i] = static_cast<uint8_t>(i * 17);
    assert(account_uid_hex(uid) == "00112233445566778899aabbccddeeff");
    printf("test_uid_hex PASSED\n");
}

static void test_round_trip() {
    AccountMap map;
    account_map_set(&map, UID_A, user("bob", "Bob"));
    account_map_set(&map, UID_B, user("K_vin-1a2b", "K\xc3\xa9vin"));
    account_map_set(&map, UID_A, user("al", "Al\tice\n"));  // replaces; tab/newline sanitized
    assert(save_account_map(PATH, map));

    AccountMap loaded;
    assert(load_account_map(PATH, &loaded));
    assert(loaded.size() == 2);
    WsUser u;
    assert(account_map_lookup(loaded, UID_A, &u));
    assert(u.slug == "al" && u.name == "Al ice ");
    assert(account_map_lookup(loaded, UID_B, &u));
    assert(u.slug == "K_vin-1a2b" && u.name == "K\xc3\xa9vin");
    remove(PATH);
    printf("test_round_trip PASSED\n");
}

static void test_unknown_uid() {
    AccountMap map;
    account_map_set(&map, UID_A, user("bob", "Bob"));
    WsUser u = user("keep", "keep");
    assert(!account_map_lookup(map, UID_B, &u));
    assert(u.slug == "keep");
    printf("test_unknown_uid PASSED\n");
}

static void test_missing_file_is_empty() {
    remove(PATH);
    AccountMap map;
    account_map_set(&map, UID_A, user("bob", "Bob"));
    assert(!load_account_map(PATH, &map));
    assert(map.empty());
    printf("test_missing_file_is_empty PASSED\n");
}

static void test_malformed_lines_skipped() {
    write_file(std::string(UID_A) + "\tbob\tBob\n"
               "garbage line\n"
               "0123\tshort\tuid\n" +
               std::string(UID_B) + "\t\tNo slug\n"
               "\n" +
               std::string("ABCDEF9876543210FEDCBA9876543210") + "\tcarl\tCarl\r\n");
    AccountMap map;
    assert(load_account_map(PATH, &map));
    assert(map.size() == 2);
    WsUser u;
    assert(account_map_lookup(map, UID_A, &u) && u.slug == "bob" && u.name == "Bob");
    assert(!account_map_lookup(map, UID_B, &u));
    assert(account_map_lookup(map, "abcdef9876543210fedcba9876543210", &u));
    assert(u.slug == "carl" && u.name == "Carl");
    remove(PATH);
    printf("test_malformed_lines_skipped PASSED\n");
}

int main() {
    test_uid_hex();
    test_round_trip();
    test_unknown_uid();
    test_missing_file_is_empty();
    test_malformed_lines_skipped();
    printf("All account_map tests PASSED\n");
    return 0;
}
