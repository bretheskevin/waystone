#ifndef WAYSTONE_ACCOUNT_MAP_H
#define WAYSTONE_ACCOUNT_MAP_H

#include <cstdint>
#include <map>
#include <string>
#include "users.h"

// Switch: the Waystone user each console account syncs as, chosen once and kept on the SD card.
// One line per account: <uid hex, 32 lowercase chars>\t<slug>\t<name>.
static const char* const ACCOUNT_MAP_PATH = "sdmc:/waystone/accounts.tsv";

typedef std::map<std::string, WsUser> AccountMap;  // uid hex -> user

// 32 lowercase hex chars of a 16-byte account uid.
std::string account_uid_hex(const uint8_t* uid16);

// false (map empty, logged [user]) when the file is missing or unreadable; malformed lines are
// skipped (logged).
bool load_account_map(const char* path, AccountMap* out);

// Tabs and line breaks in a name are written as spaces. false on an I/O error.
bool save_account_map(const char* path, const AccountMap& map);

bool account_map_lookup(const AccountMap& map, const std::string& uid_hex, WsUser* out);
void account_map_set(AccountMap* map, const std::string& uid_hex, const WsUser& user);

#endif
