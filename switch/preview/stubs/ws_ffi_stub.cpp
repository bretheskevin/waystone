/*
 * Preview stubs for the Waystone Rust FFI symbols (from ffi/include/waystone.h) that the
 * compiled UI files reach, stubbed to satisfy the linker.
 */
#include <cstdint>
#include <cstdlib>
#include <cstring>
#include <string>

extern "C" {
#include "waystone.h"
}

// ---------------------------------------------------------------------------
// Buffer / string lifecycle
// ---------------------------------------------------------------------------
void ws_buf_free(WsBuf buf)    { free(buf.ptr); }
void ws_string_free(char* s)   { free(s); }

// ---------------------------------------------------------------------------
// Error
// ---------------------------------------------------------------------------
const char* ws_last_error(void) { return "preview stub — no real error"; }

// ---------------------------------------------------------------------------
// Server paths
// ---------------------------------------------------------------------------
char* ws_path_segment(const char*) { return strdup("preview-seg"); }

// ---------------------------------------------------------------------------
// Save / normalise stubs (signatures mirror ffi/include/waystone.h — binary
// file-tree transport: WsBuf trees in/out, lengths as uintptr_t)
// ---------------------------------------------------------------------------
WsBuf ws_canonical_zip(const uint8_t*, uintptr_t)                              { return {nullptr, 0}; }
WsBuf ws_unzip(const uint8_t*, uintptr_t)                                      { return {nullptr, 0}; }
char* ws_content_hash(const uint8_t*, uintptr_t)                               { return strdup("preview-hash"); }
char* ws_file_hash(const uint8_t*, uintptr_t)                                  { return strdup("preview-hash"); }
char* ws_package(const char*, const uint8_t*, uintptr_t, WsBuf*)              { return strdup("{}"); }
char* ws_fold_heads(const char*)                                              { return strdup("{}"); }
char* ws_three_way_sync(const char*, const char*, const char*,
                         const char*, const char*, int)                        { return strdup("{}"); }
char* ws_decide_pull(const char*, const char*, const char*, const char*, int)  { return strdup("{}"); }

// Format-normalise stubs
WsBuf ws_checkpoint_normalize(const char*, const uint8_t*, uintptr_t)           { return {nullptr, 0}; }
int32_t ws_checkpoint_to_native(const char*, const uint8_t*, uintptr_t, WsBuf*) { return 0; }
WsBuf ws_jksv_normalize(const char*, const uint8_t*, uintptr_t)                 { return {nullptr, 0}; }
int32_t ws_jksv_to_native(const char*, const uint8_t*, uintptr_t, WsBuf*)       { return 0; }
WsBuf ws_mgba_normalize(const char*, const uint8_t*, uintptr_t)                 { return {nullptr, 0}; }
int32_t ws_mgba_to_native(const char*, const uint8_t*, uintptr_t, WsBuf*)       { return 0; }
WsBuf ws_twilight_normalize(const uint8_t*, uintptr_t)                          { return {nullptr, 0}; }
int32_t ws_twilight_to_native(const char*, const uint8_t*, uintptr_t, WsBuf*)   { return 0; }

// Preview only: any version other than the running one counts as newer (the real compare is core's).
bool ws_version_newer(const char* latest, const char* current) {
    return latest && current && std::strcmp(latest, current) != 0;
}
