#include "account_map.h"
#include <cctype>
#include <cstdio>

std::string account_uid_hex(const uint8_t* uid16) {
    static const char* const HEX = "0123456789abcdef";
    std::string out;
    out.reserve(32);
    for (int i = 0; i < 16; i++) {
        out += HEX[uid16[i] >> 4];
        out += HEX[uid16[i] & 0x0f];
    }
    return out;
}

static bool normalize_uid(const std::string& in, std::string* out) {
    if (in.size() != 32) return false;
    out->assign(in);
    for (size_t i = 0; i < out->size(); i++) {
        unsigned char c = static_cast<unsigned char>((*out)[i]);
        if (!isxdigit(c)) return false;
        (*out)[i] = static_cast<char>(tolower(c));
    }
    return true;
}

static std::string one_line(const std::string& s) {
    std::string out(s);
    for (size_t i = 0; i < out.size(); i++)
        if (out[i] == '\t' || out[i] == '\n' || out[i] == '\r') out[i] = ' ';
    return out;
}

// "<uid>\t<slug>\t<name>" -> entry; false when malformed.
static bool parse_line(std::string line, std::string* uid, WsUser* user) {
    while (!line.empty() && (line[line.size() - 1] == '\r' || line[line.size() - 1] == '\n'))
        line.erase(line.size() - 1);
    size_t t1 = line.find('\t');
    if (t1 == std::string::npos) return false;
    size_t t2 = line.find('\t', t1 + 1);
    if (t2 == std::string::npos) return false;
    if (!normalize_uid(line.substr(0, t1), uid)) return false;
    user->slug = line.substr(t1 + 1, t2 - t1 - 1);
    user->name = line.substr(t2 + 1);
    if (user->slug.empty()) return false;
    if (user->name.empty()) user->name = user->slug;
    return true;
}

bool load_account_map(const char* path, AccountMap* out) {
    out->clear();
    FILE* f = fopen(path, "rb");
    if (!f) {
        printf("[user] account map %s unreadable (no account mapped yet)\n", path);
        return false;
    }
    std::string line;
    int lineno = 0, skipped = 0;
    char buf[512];
    while (fgets(buf, sizeof buf, f)) {
        line += buf;
        if (line.empty() || (line[line.size() - 1] != '\n' && !feof(f))) continue;
        lineno++;
        std::string uid;
        WsUser user;
        bool blank = line.find_first_not_of("\r\n") == std::string::npos;
        if (!blank) {
            if (parse_line(line, &uid, &user)) {
                (*out)[uid] = user;
            } else {
                skipped++;
                printf("[user] account map line %d malformed, skipped\n", lineno);
            }
        }
        line.clear();
    }
    fclose(f);
    printf("[user] account map %s: %zu account(s) loaded, %d line(s) skipped\n", path, out->size(),
           skipped);
    return true;
}

bool save_account_map(const char* path, const AccountMap& map) {
    std::string body;
    for (AccountMap::const_iterator it = map.begin(); it != map.end(); ++it)
        body += it->first + "\t" + one_line(it->second.slug) + "\t" + one_line(it->second.name) + "\n";
    FILE* f = fopen(path, "wb");
    if (!f) {
        printf("[user] account map %s: open for write FAILED\n", path);
        return false;
    }
    size_t written = fwrite(body.data(), 1, body.size(), f);
    bool ok = fclose(f) == 0 && written == body.size();
    printf("[user] account map %s: %zu account(s) saved %s\n", path, map.size(), ok ? "ok" : "FAILED");
    return ok;
}

bool account_map_lookup(const AccountMap& map, const std::string& uid_hex, WsUser* out) {
    AccountMap::const_iterator it = map.find(uid_hex);
    if (it == map.end()) return false;
    *out = it->second;
    return true;
}

void account_map_set(AccountMap* map, const std::string& uid_hex, const WsUser& user) {
    (*map)[uid_hex] = user;
}
