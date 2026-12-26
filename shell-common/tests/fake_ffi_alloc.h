// Fake FFI allocations shared by the host tests: each dup_c / dup_buf is counted in g_live and
// released by the ws_*_free stubs, so `assert(g_live == 0)` catches a leaked FFI result.
#ifndef WAYSTONE_TESTS_FAKE_FFI_ALLOC_H
#define WAYSTONE_TESTS_FAKE_FFI_ALLOC_H

#include <cstdlib>
#include <cstring>
#include <string>

struct Vault;
extern "C" {
#include "waystone.h"
}

static int g_live = 0;

static inline char* dup_c(const std::string& s) {
    char* p = (char*)malloc(s.size() + 1);
    memcpy(p, s.c_str(), s.size() + 1);
    g_live++;
    return p;
}

static inline WsBuf dup_buf(const uint8_t* d, size_t n) {
    WsBuf b;
    b.ptr = (uint8_t*)malloc(n ? n : 1);
    if (n) memcpy(b.ptr, d, n);
    b.len = n;
    g_live++;
    return b;
}

extern "C" {
void ws_buf_free(WsBuf b) { if (b.ptr) { free(b.ptr); g_live--; } }
void ws_string_free(char* s) { if (s) { free(s); g_live--; } }
const char* ws_last_error(void) { return "fake"; }
}

#endif
