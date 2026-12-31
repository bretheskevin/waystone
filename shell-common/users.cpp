#include "users.h"
#include "sync_summary.h"  // href_last_segment
#include <algorithm>
#include <cctype>
#include <cstdio>
#include <set>

extern "C" {
#include "waystone.h"
}

static const char* const USERS_DIR = "users";

static std::string user_dir(const std::string& slug) {
    return std::string(USERS_DIR) + "/" + slug;
}

static std::string user_json_path(const std::string& slug) {
    return user_dir(slug) + "/user.json";
}

static std::string lower(const std::string& s) {
    std::string out(s);
    for (size_t i = 0; i < out.size(); i++)
        out[i] = static_cast<char>(tolower(static_cast<unsigned char>(out[i])));
    return out;
}

static bool by_name(const WsUser& a, const WsUser& b) {
    std::string la = lower(a.name), lb = lower(b.name);
    if (la != lb) return la < lb;
    return a.slug < b.slug;
}

static std::string without_trailing_slashes(std::string href) {
    while (!href.empty() && href[href.size() - 1] == '/') href.erase(href.size() - 1);
    return href;
}

// The users/ collection's own href in a PROPFIND listing (a Depth 1 answer lists it too): the
// shortest href ending in "users", so a user whose slug is "users" lies under it and stays
// listed (sync::users::child_slugs on the Rust side). "" when there is none.
static std::string collection_href(const std::vector<std::string>& hrefs) {
    std::string best;
    for (size_t i = 0; i < hrefs.size(); i++) {
        std::string h = without_trailing_slashes(hrefs[i]);
        if (href_last_segment(h) == USERS_DIR && (best.empty() || h.size() < best.size())) best = h;
    }
    return best;
}

// GET users/<slug>/user.json: 0 = found (*name set, "" when it holds none), 1 = absent, -1 = error.
static int read_user_name(const WebDavCfg& root, const std::string& slug, std::string* name) {
    name->clear();
    std::vector<uint8_t> body;
    std::string path = user_json_path(slug);
    int rc = webdav_get(root, path.c_str(), &body);
    if (rc != 0) return rc;
    char* raw = ws_user_name_from_json(body.empty() ? reinterpret_cast<const uint8_t*>("") : body.data(),
                                       body.size());
    if (raw) {
        *name = raw;
        ws_string_free(raw);
    } else {
        printf("[user] %s holds no name\n", path.c_str());
    }
    return 0;
}

bool list_users(const WebDavCfg& root, std::vector<WsUser>* out) {
    out->clear();
    printf("[user] listing users ...\n");
    std::vector<std::string> hrefs;
    int rc = webdav_propfind(root, USERS_DIR, &hrefs);
    if (rc != 0) {
        printf("[user] PROPFIND %s failed rc=%d\n", USERS_DIR, rc);
        return false;
    }
    const std::string collection = collection_href(hrefs);
    std::set<std::string> seen;
    for (size_t i = 0; i < hrefs.size(); i++) {
        if (without_trailing_slashes(hrefs[i]) == collection) continue;
        std::string slug = href_last_segment(hrefs[i]);
        if (slug.empty() || !seen.insert(slug).second) continue;
        WsUser u;
        u.slug = slug;
        int grc = read_user_name(root, slug, &u.name);
        if (grc < 0) printf("[user] GET %s failed rc=%d (name falls back to the slug)\n",
                            user_json_path(slug).c_str(), grc);
        else if (grc == 1) printf("[user] %s has no user.json (name = slug)\n", slug.c_str());
        if (u.name.empty()) u.name = slug;
        out->push_back(u);
    }
    std::sort(out->begin(), out->end(), by_name);
    printf("[user] %zu user(s) listed%s\n", out->size(), hrefs.empty() ? " (no users/ yet)" : "");
    return true;
}

bool create_user(const WebDavCfg& root, const std::string& name, WsUser* out) {
    char* raw = ws_user_slug(name.c_str());
    if (!raw) {
        printf("[user] create: no slug for name '%s' (%s)\n", name.c_str(), ws_last_error());
        return false;
    }
    std::string slug(raw);
    ws_string_free(raw);
    WsBuf json = ws_user_json(name.c_str());
    if (!json.ptr) {
        printf("[user] create: ws_user_json failed (%s)\n", ws_last_error());
        return false;
    }
    std::vector<uint8_t> body(json.ptr, json.ptr + json.len);
    ws_buf_free(json);
    // The trimmed name, as user.json stores it (core::users::user_json).
    char* trimmed = ws_user_name_from_json(body.data(), body.size());
    const std::string display = trimmed ? trimmed : name;
    if (trimmed) ws_string_free(trimmed);
    printf("[user] create '%s' -> users/%s ...\n", display.c_str(), slug.c_str());

    if (!ensure_user_space(root, slug)) return false;

    std::string stored;
    int grc = read_user_name(root, slug, &stored);
    if (grc < 0) {
        printf("[user] create: GET %s failed rc=%d\n", user_json_path(slug).c_str(), grc);
        return false;
    }
    if (grc == 0) {
        out->slug = slug;
        // An unreadable user.json keeps the typed name, like sync::users::create_user.
        out->name = stored.empty() ? display : stored;
        printf("[user] create: users/%s already exists as '%s' (user.json kept)\n", slug.c_str(),
               out->name.c_str());
        return true;
    }

    std::string path = user_json_path(slug);
    int prc = webdav_put_if_absent(root, path.c_str(), body.data(), body.size());
    if (prc != 0) {
        printf("[user] create: PUT %s failed rc=%d\n", path.c_str(), prc);
        return false;
    }
    out->slug = slug;
    out->name = display;
    printf("[user] create: users/%s created for '%s'\n", slug.c_str(), out->name.c_str());
    return true;
}

bool ensure_user_space(const WebDavCfg& root, const std::string& slug) {
    if (slug.empty()) {
        printf("[user] ensure space: no user slug\n");
        return false;
    }
    std::string dir = user_dir(slug);
    int rc = webdav_mkdir_p(root, dir.c_str());
    if (rc != 0) {
        printf("[user] ensure space %s failed rc=%d\n", dir.c_str(), rc);
        return false;
    }
    printf("[user] ensure space %s ok\n", dir.c_str());
    return true;
}

std::string user_dav_url(const std::string& server_url, const std::string& slug) {
    if (slug.empty()) {
        printf("[user] user_dav_url: no user slug\n");
        return "";
    }
    char* raw = ws_user_base_url(server_url.c_str(), slug.c_str());
    if (!raw) {
        printf("[user] user_dav_url failed for slug '%s' (%s)\n", slug.c_str(), ws_last_error());
        return "";
    }
    std::string url(raw);
    ws_string_free(raw);
    return url;
}

std::string session_sync_url(const std::string& server_url, const std::string& slug,
                             const std::string& name) {
    if (slug.empty()) {
        printf("[session] no Waystone user: sync space cleared\n");
        return "";
    }
    std::string url = user_dav_url(server_url, slug);
    printf("[session] sync space -> users/%s ('%s')%s\n", slug.c_str(), name.c_str(),
           url.empty() ? " FAILED: no URL" : "");
    return url;
}

void prepare_user_space(const WebDavCfg& root, const std::string& slug) {
    if (!ensure_user_space(root, slug))
        printf("[session] users/%s not ensured (not fatal, the sync creates it)\n", slug.c_str());
}
