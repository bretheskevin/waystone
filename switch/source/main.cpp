#include <cstdio>
#include <cstdlib>
#include <sys/stat.h>
#include <sys/types.h>
#include <switch.h>
#include <curl/curl.h>

extern "C" {
#include "waystone.h"
}

#include "net.h"
#include "saves.h"
#include "sync.h"

#ifndef WAYSTONE_WEBDAV_URL
#define WAYSTONE_WEBDAV_URL "https://CHANGEME"
#endif
#ifndef WAYSTONE_WEBDAV_USER
#define WAYSTONE_WEBDAV_USER "changeme"
#endif
#ifndef WAYSTONE_WEBDAV_PASS
#define WAYSTONE_WEBDAV_PASS "changeme"
#endif

int main(int argc, char* argv[]) {
    consoleInit(nullptr);
    padConfigureInput(1, HidNpadStyleSet_NpadStandard);
    PadState pad;
    padInitializeDefault(&pad);

    printf("=== Waystone Switch Save Engine ===\n\n");

    // -- Account --
    {
        AccountUid uid = {};
        if (!get_active_account(&uid)) {
            printf("FATAL: no account\n");
            goto cleanup;
        }
        printf("Account UID: %016lX%016lX\n", uid.uid[0], uid.uid[1]);

        // -- Device ID --
        {
            std::string device_id = get_device_id();
            if (device_id.empty()) {
                printf("FATAL: could not get device ID\n");
                goto cleanup;
            }
            printf("Device ID: %s\n\n", device_id.c_str());

            // -- Network --
            socketInitializeDefault();
            romfsInit();
            if (curl_global_init(CURL_GLOBAL_DEFAULT) != CURLE_OK) {
                printf("FATAL: curl_global_init failed\n");
                romfsExit();
                socketExit();
                goto cleanup;
            }

            WebDavCfg dav = {
                WAYSTONE_WEBDAV_URL,
                WAYSTONE_WEBDAV_USER,
                WAYSTONE_WEBDAV_PASS
            };

            // -- List titles --
            printf("--- Enumerating titles ---\n");
            std::vector<TitleInfo> titles = list_titles(dav, uid);
            printf("Found %zu titles\n\n", titles.size());

            // -- Sync run: one WebDAV session, decide-first single pass --
            WebDavSession* sess = webdav_session_begin(dav);
            if (!sess) {
                printf("[sync] FATAL: webdav_session_begin failed\n");
            } else {
                WaystoneShellConfig console_cfg;  // defaults: NewestWins + safety backup on
                SyncEngineCfg ecfg = sync_cfg_from(console_cfg, device_id.c_str());
                ShellOps ops = nx_shell_ops(&uid);
                printf("--- Sync (decide-first, policy=%d) ---\n", ecfg.conflict_policy);
                int ok_count = 0, failed_count = 0;
                for (size_t i = 0; i < titles.size(); i++) {
                    printf("[%zu/%zu] %s (TID %016lX)\n", i + 1, titles.size(),
                           titles[i].name.c_str(), titles[i].title_id);
                    TitleTally t = sync_title(&titles[i], titles[i].name.c_str(), ops, ecfg, sess,
                                              nullptr);
                    TitleState fs = final_title_state(t);
                    printf("[sync]   -> %s %s\n", title_state_label(fs), t.reason.c_str());
                    if (fs == TitleState::Failed) failed_count++; else ok_count++;
                }
                printf("\n=== Sync done: %d ok, %d failed ===\n", ok_count, failed_count);
                webdav_session_end(sess);
            }

            curl_global_cleanup();
            romfsExit();
            socketExit();
        }
    }

cleanup:

    printf("\nPress + to exit.\n");
    while (appletMainLoop()) {
        padUpdate(&pad);
        if (padGetButtonsDown(&pad) & HidNpadButton_Plus) break;
        consoleUpdate(nullptr);
    }

    consoleExit(nullptr);
    return 0;
}
