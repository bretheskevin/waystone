// Host-only test for WebDavSession connection reuse.
// Build (from repo root):
//   cargo build -p waystone-ffi
//   g++ -std=c++11 -fno-exceptions -fno-rtti -Wall -Wextra \
//     -I shell-common -I ffi/include \
//     shell-common/tests/test_net_session.cpp shell-common/net.cpp \
//     target/debug/libwaystone_ffi.a -liconv -lSystem -lc -lm \
//     -o /tmp/test_net_session -lcurl && /tmp/test_net_session
// Requires a local dufs server (same as the desktop webdav tests):
//   docker run --rm -d --name waystone-dufs-test -p 5099:5000 \
//     -v /tmp/waystone-dufs-test-data:/data sigoden/dufs:v0.43.0 /data --allow-all
// Skips the dufs tests with a printed notice when the server is unreachable; the refused-login
// test runs against a forked one-shot stub server and needs no dufs.
// Re-runs are idempotent: MKCOL 405 maps to 0, PUT overwrites.
#include "net.h"
#include <curl/curl.h>
#include <cassert>
#include <cstdio>
#include <cstring>
#include <netinet/in.h>
#include <sys/socket.h>
#include <sys/wait.h>
#include <unistd.h>

static const char* BASE = "http://localhost:5099";

static WebDavCfg test_cfg() {
    WebDavCfg cfg = { BASE, nullptr, nullptr };
    return cfg;
}

static bool server_reachable() {
    WebDavCfg cfg = test_cfg();
    std::vector<std::string> hrefs;
    // PROPFIND the root; transport error (-1) = server down. 404/2xx both mean "up".
    return webdav_propfind(cfg, "", &hrefs) != -1;
}

static void test_session_round_trip() {
    WebDavCfg cfg = test_cfg();
    WebDavSession* s = webdav_session_begin(cfg);
    assert(s != nullptr);

    assert(webdav_mkdir_p_s(s, "ws-net-session-test/sub") == 0);

    const uint8_t payload[] = {0xDE, 0xAD, 0xBE, 0xEF};
    assert(webdav_put_s(s, "ws-net-session-test/blob.bin",
                        payload, sizeof(payload)) == 0);

    std::vector<uint8_t> out;
    assert(webdav_get_s(s, "ws-net-session-test/blob.bin", &out) == 0);
    assert(out.size() == sizeof(payload));
    assert(memcmp(out.data(), payload, sizeof(payload)) == 0);

    assert(webdav_exists_s(s, "ws-net-session-test/blob.bin") == 1);
    assert(webdav_exists_s(s, "ws-net-session-test/nope.bin") == 0);

    // 404 semantics through a session: rc 1, out cleared (None).
    assert(webdav_get_s(s, "ws-net-session-test/nope.bin", &out) == 1);
    assert(out.empty());

    std::vector<std::string> hrefs;
    assert(webdav_propfind_s(s, "ws-net-session-test", &hrefs) == 0);
    assert(!hrefs.empty());

    // The whole point: all of the above (8 transfers) reused one TCP connection.
    assert(webdav_session_num_connects(s) == 1);

    webdav_session_end(s);
    printf("test_session_round_trip PASSED\n");
}

static void test_no_option_leak_after_mkcol_and_head() {
    WebDavCfg cfg = test_cfg();
    WebDavSession* s = webdav_session_begin(cfg);
    assert(s != nullptr);

    const uint8_t payload[] = {0x01, 0x02, 0x03};
    assert(webdav_put_s(s, "ws-net-session-test/leak.bin",
                        payload, sizeof(payload)) == 0);

    // mkcol sets CUSTOMREQUEST "MKCOL"; exists sets NOBODY. A following GET must
    // still be a real GET with a body (guards the curl_easy_reset discipline).
    assert(webdav_mkcol_s(s, "ws-net-session-test/leakdir") == 0);
    assert(webdav_exists_s(s, "ws-net-session-test/leak.bin") == 1);

    std::vector<uint8_t> out;
    assert(webdav_get_s(s, "ws-net-session-test/leak.bin", &out) == 0);
    assert(out.size() == sizeof(payload));
    assert(memcmp(out.data(), payload, sizeof(payload)) == 0);

    webdav_session_end(s);
    printf("test_no_option_leak_after_mkcol_and_head PASSED\n");
}

static void test_compat_one_shot() {
    WebDavCfg cfg = test_cfg();
    const uint8_t payload[] = {0xAA};
    assert(webdav_put(cfg, "ws-net-session-test/compat.bin",
                      payload, sizeof(payload)) == 0);
    std::vector<uint8_t> out;
    assert(webdav_get(cfg, "ws-net-session-test/compat.bin", &out) == 0);
    assert(out.size() == 1 && out[0] == 0xAA);
    assert(webdav_get(cfg, "ws-net-session-test/definitely-not-there.bin", &out) == 1);
    assert(out.empty());
    printf("test_compat_one_shot PASSED\n");
}

static void test_session_end_nullptr() {
    webdav_session_end(nullptr); // must be a no-op (no crash)
    assert(webdav_session_num_connects(nullptr) == 0);
    printf("test_session_end_nullptr PASSED\n");
}

static void test_check_login() {
    assert(webdav_check_login(test_cfg()) == 0);
    printf("test_check_login PASSED\n");
}

// A forked one-shot HTTP server that answers every request with 401: the refused login keeps its
// HTTP status (the setup / log-in screens show it); a server that is down gives -1.
static void test_check_login_refused_and_down() {
    int srv = socket(AF_INET, SOCK_STREAM, 0);
    assert(srv >= 0);
    int one = 1;
    setsockopt(srv, SOL_SOCKET, SO_REUSEADDR, &one, sizeof one);
    sockaddr_in addr;
    memset(&addr, 0, sizeof addr);
    addr.sin_family = AF_INET;
    addr.sin_addr.s_addr = htonl(INADDR_LOOPBACK);
    assert(bind(srv, reinterpret_cast<sockaddr*>(&addr), sizeof addr) == 0);
    assert(listen(srv, 1) == 0);
    socklen_t len = sizeof addr;
    assert(getsockname(srv, reinterpret_cast<sockaddr*>(&addr), &len) == 0);
    pid_t pid = fork();
    assert(pid >= 0);
    if (pid == 0) {
        int c = accept(srv, nullptr, nullptr);
        char buf[4096];
        ssize_t got = read(c, buf, sizeof buf);
        (void)got;
        const char* resp = "HTTP/1.1 401 Unauthorized\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
        ssize_t sent = write(c, resp, strlen(resp));
        (void)sent;
        close(c);
        _exit(0);
    }
    close(srv);
    char url[64];
    snprintf(url, sizeof url, "http://127.0.0.1:%d", ntohs(addr.sin_port));
    WebDavCfg refused = { url, "u", "wrong" };
    assert(webdav_check_login(refused) == 401);
    waitpid(pid, nullptr, 0);

    WebDavCfg down = { "http://localhost:1", "u", "p" };
    assert(webdav_check_login(down) == -1);
    printf("test_check_login_refused_and_down PASSED\n");
}

int main() {
    curl_global_init(CURL_GLOBAL_DEFAULT);
    test_check_login_refused_and_down();
    if (!server_reachable()) {
        printf("SKIP: no WebDAV server at %s (start dufs -- see header)\n", BASE);
        return 0;
    }
    test_session_round_trip();
    test_no_option_leak_after_mkcol_and_head();
    test_compat_one_shot();
    test_session_end_nullptr();
    test_check_login();
    printf("ALL TESTS PASSED\n");
    return 0;
}
