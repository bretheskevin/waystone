#include "title_index_publish.h"
#include "ffi_err.h"
#include "wall_clock.h"

#include <cstdio>

std::string title_index_lines(const std::vector<std::pair<std::string, std::string> >& titles) {
    std::string out;
    for (size_t i = 0; i < titles.size(); i++) {
        std::string name = titles[i].second;
        for (size_t j = 0; j < name.size(); j++)
            if (name[j] == '\t' || name[j] == '\r' || name[j] == '\n') name[j] = ' ';
        out += titles[i].first;
        out += '\t';
        out += name;
        out += '\n';
    }
    return out;
}

// `why`: ffi_err() after an FFI step; WebDAV steps carry their cause in `err` alone.
static int publish_failed(const char* step, int err, const char* why, unsigned long long t0) {
    printf("[titles] publish failed (step=%s, err=%d): %s (after %llu ms)\n", step, err, why,
           wall_ms_since(t0));
    return err < 0 ? err : -1;
}

int publish_title_index(const WsVault* vault, const WebDavCfg& dav, const char* system,
                        const std::string& device_id,
                        const std::vector<std::pair<std::string, std::string> >& titles) {
    static std::string last_published;
    static bool published = false;

    std::string lines = title_index_lines(titles);
    if (published && lines == last_published) {
        printf("[titles] index unchanged, not republished (%zu title(s))\n", titles.size());
        return 0;
    }

    unsigned long long t0 = wall_now_ms();
    char* path = ws_title_index_path(vault, system, device_id.c_str());
    if (!path) return publish_failed("path", -1, ffi_err(), t0);
    std::string remote = path;
    ws_string_free(path);
    printf("[titles] publish %zu title(s) -> %s\n", titles.size(), remote.c_str());

    std::string parent = remote.substr(0, remote.rfind('/'));
    int mrc = webdav_mkdir_p(dav, parent.c_str());
    if (mrc != 0) return publish_failed("mkdir", mrc, "webdav", t0);

    WsBuf enc = ws_title_index_encode(vault, device_id.c_str(), lines.c_str());
    if (!enc.ptr) return publish_failed("encode", -1, ffi_err(), t0);

    int prc = webdav_put(dav, remote.c_str(), enc.ptr, enc.len);
    size_t sent = enc.len;
    ws_buf_free(enc);
    if (prc != 0) return publish_failed("put", prc, "webdav", t0);

    last_published = lines;
    published = true;
    printf("[titles] publish done in %llu ms (%zu bytes)\n", wall_ms_since(t0), sent);
    return 0;
}
