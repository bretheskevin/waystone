/*
 * Preview stubs for shell-common/wsconfig.h.
 * wsconfig_save is called by SetupActivity once the login check passes and by
 * Forget server (UnlockActivity); the preview never writes config.json.
 */
#include "wsconfig.h"

WaystoneShellConfig wsconfig_load(const char* /*path*/)
{
    return WaystoneShellConfig{};
}

bool wsconfig_save(const WaystoneShellConfig& /*cfg*/, const char* /*path*/)
{
    return true;
}
