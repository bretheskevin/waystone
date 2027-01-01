#include <cstdio>
#include <cstdlib>
#include <malloc.h>
#include <sys/stat.h>
#include <sys/types.h>
#include <3ds.h>
#include <sys/select.h>
#include <curl/curl.h>

extern "C" {
#include "waystone.h"
}

#include "net.h"
#include "saves.h"
#include "sync.h"
#include "wsconfig.h"

#ifndef WAYSTONE_WEBDAV_URL
#define WAYSTONE_WEBDAV_URL "http://CHANGEME"
#endif
#ifndef WAYSTONE_WEBDAV_USER
#define WAYSTONE_WEBDAV_USER "changeme"
#endif
#ifndef WAYSTONE_WEBDAV_PASS
#define WAYSTONE_WEBDAV_PASS "changeme"
#endif

int main(int argc, char* argv[]) {
    u32* SOC_buffer = static_cast<u32*>(memalign(0x1000, 0x100000));
    bool ps_ok      = false;
    bool soc_ok     = false;
    bool romfs_ok   = false;
    bool curl_ok    = false;

    gfxInitDefault();
    consoleInit(GFX_TOP, NULL);

    printf("=== Waystone 3DS Save Engine ===\n\n");

    if (!SOC_buffer) {
        printf("FATAL: SOC buffer alloc failed\n");
        goto cleanup;
    }

    if (psInit() != 0) {
        printf("FATAL: psInit failed\n");
        goto cleanup;
    }
    ps_ok = true;

    if (socInit(SOC_buffer, 0x100000) != 0) {
        printf("FATAL: socInit failed\n");
        goto cleanup;
    }
    soc_ok = true;

    if (romfsInit() != 0) {
        printf("FATAL: romfsInit failed\n");
        goto cleanup;
    }
    romfs_ok = true;

    if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) {
        printf("FATAL: curl_global_init failed\n");
        goto cleanup;
    }
    curl_ok = true;

    // -- Device ID + sync --
    {
        std::string device_id = get_device_id();
        if (device_id.empty()) {
            printf("FATAL: could not get device ID\n");
            goto cleanup;
        }
        printf("Device ID: %s\n\n", device_id.c_str());

        WebDavCfg dav = {WAYSTONE_WEBDAV_URL, WAYSTONE_WEBDAV_USER, WAYSTONE_WEBDAV_PASS};

        printf("--- Enumerating titles ---\n");
        std::vector<TitleInfo> titles = list_titles(dav);
        printf("Found %zu titles\n\n", titles.size());

        WebDavSession* sess = webdav_session_begin(dav);
        if (!sess) {
            printf("FATAL: webdav_session_begin failed\n");
        } else {
            WaystoneShellConfig console_cfg;  // defaults: NewestWins + safety backup on
            SyncEngineCfg ecfg = sync_cfg_from(console_cfg, device_id.c_str());
            printf("--- Sync (decide-first, policy=%d) ---\n", ecfg.conflict_policy);
            int ok_count = 0, failed_count = 0;
            for (size_t i = 0; i < titles.size(); i++) {
                printf("[%zu/%zu] %s (TID %016llX)\n", i + 1, titles.size(), titles[i].name.c_str(),
                       static_cast<unsigned long long>(titles[i].title_id));
                TitleTally t = sync_title(&titles[i], titles[i].name.c_str(), ctr_shell_ops(), ecfg,
                                          sess, 0);
                TitleState fs = final_title_state(t);
                printf("  -> %s %s\n", title_state_label(fs), t.reason.c_str());
                if (fs == TitleState::Failed) failed_count++; else ok_count++;
            }
            printf("\n=== Sync done: %d ok, %d failed ===\n", ok_count, failed_count);
            webdav_session_end(sess);
        }
    }

cleanup:
    if (curl_ok) curl_global_cleanup();
    if (romfs_ok) romfsExit();
    if (soc_ok) socExit();
    if (ps_ok) psExit();
    free(SOC_buffer);

    printf("\nPress START to exit.\n");
    while (aptMainLoop()) {
        hidScanInput();
        u32 kDown = hidKeysDown();
        if (kDown & KEY_START) break;
        gfxFlushBuffers();
        gfxSwapBuffers();
        gspWaitForVBlank();
    }

    gfxExit();
    return 0;
}
