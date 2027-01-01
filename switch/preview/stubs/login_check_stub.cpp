// Preview stub for webdav_check_login (shell-common/net.cpp is not linked into the preview):
// answers from g_preview_login_rc, which a mode sets (0 = login accepted).
#include "net.h"
#include <cstdio>

int g_preview_login_rc = 0;

int webdav_check_login(const WebDavCfg&) {
    printf("[net] preview stub: login check -> rc=%d\n", g_preview_login_rc);
    return g_preview_login_rc;
}
