#include "session_store.h"
#include "secure_clear.h"
#include <cstdio>
#include <cstring>
#include <sys/stat.h>
#include <vector>

extern "C" {
#include "waystone.h"
}

static DeviceKeyFn g_device_key_fn = nullptr;

void session_store_set_device_key_fn(DeviceKeyFn fn) { g_device_key_fn = fn; }

// "WS02" = password-only format; any other header (the older "WS01" included) is not read.
static const char MAGIC[4] = {'W', 'S', '0', '2'};
// Prefix of the de-obfuscated payload: a wrong device key or a corrupt file never yields it.
static const char PAYLOAD_TAG[4] = {'W', 'S', 'P', 'W'};
static const uint32_t MAX_PAYLOAD = 4 + 0xFFFF;

// XOR `buf` with the device keystream: block i = SHA-256("waystone-session-v2" || device_key ||
// u32le(i)) via ws_content_hash. Obfuscation against casual reads of the SD card, not encryption.
static bool apply_device_keystream(uint8_t* buf, size_t len) {
    if (!g_device_key_fn) {
        printf("[session] no device key function set\n");
        return false;
    }
    uint8_t device_key[64];
    size_t device_key_len = sizeof(device_key);
    if (!g_device_key_fn(device_key, &device_key_len) || device_key_len > sizeof(device_key)) {
        secure_clear(device_key, sizeof(device_key));
        printf("[session] device key unavailable\n");
        return false;
    }

    const char* domain = "waystone-session-v2";
    const size_t domain_len = strlen(domain);
    std::vector<uint8_t> input(domain_len + device_key_len + 4);
    memcpy(&input[0], domain, domain_len);
    memcpy(&input[domain_len], device_key, device_key_len);
    secure_clear(device_key, sizeof(device_key));
    const size_t ctr_at = domain_len + device_key_len;

    bool ok = true;
    for (size_t off = 0, block = 0; off < len; off += 32, block++) {
        input[ctr_at] = static_cast<uint8_t>(block & 0xFF);
        input[ctr_at + 1] = static_cast<uint8_t>((block >> 8) & 0xFF);
        input[ctr_at + 2] = static_cast<uint8_t>((block >> 16) & 0xFF);
        input[ctr_at + 3] = static_cast<uint8_t>((block >> 24) & 0xFF);
        char* hex = ws_content_hash(&input[0], input.size());
        if (!hex || strlen(hex) < 64) {
            printf("[session] keystream hash failed\n");
            ws_string_free(hex);
            ok = false;
            break;
        }
        for (size_t i = 0; i < 32 && off + i < len; i++) {
            unsigned byte = 0;
            sscanf(hex + i * 2, "%2x", &byte);
            buf[off + i] ^= static_cast<uint8_t>(byte);
        }
        secure_clear(hex, strlen(hex));
        ws_string_free(hex);
    }
    secure_clear(&input[0], input.size());
    return ok;
}

bool session_store_save(const std::string& webdav_pass) {
    if (webdav_pass.size() > 0xFFFF) {
        printf("[session] save refused: password too long (%zu bytes)\n", webdav_pass.size());
        return false;
    }
    std::vector<uint8_t> payload(4 + webdav_pass.size());
    memcpy(&payload[0], PAYLOAD_TAG, 4);
    if (!webdav_pass.empty()) memcpy(&payload[4], webdav_pass.data(), webdav_pass.size());
    if (!apply_device_keystream(&payload[0], payload.size())) {
        secure_clear(&payload[0], payload.size());
        return false;
    }

    mkdir("sdmc:/waystone", 0755);
    FILE* f = fopen(SESSION_STORE_PATH, "wb");
    if (!f) {
        printf("[session] save failed: cannot open %s\n", SESSION_STORE_PATH);
        return false;
    }
    uint32_t n = static_cast<uint32_t>(payload.size());
    uint8_t len_bytes[4] = {
        static_cast<uint8_t>(n & 0xFF),
        static_cast<uint8_t>((n >> 8) & 0xFF),
        static_cast<uint8_t>((n >> 16) & 0xFF),
        static_cast<uint8_t>((n >> 24) & 0xFF),
    };
    bool ok = (fwrite(MAGIC, 1, 4, f) == 4)
           && (fwrite(len_bytes, 1, 4, f) == 4)
           && (fwrite(&payload[0], 1, payload.size(), f) == payload.size());
    fclose(f);
    if (!ok) printf("[session] save failed: short write to %s\n", SESSION_STORE_PATH);
    return ok;
}

bool session_store_load(std::string& pass_out) {
    zeroize_string(pass_out);
    FILE* f = fopen(SESSION_STORE_PATH, "rb");
    if (!f) {
        printf("[session] no session.bin\n");
        return false;
    }
    char magic[4];
    uint8_t len_bytes[4];
    if (fread(magic, 1, 4, f) != 4 || memcmp(magic, MAGIC, 4) != 0 ||
        fread(len_bytes, 1, 4, f) != 4) {
        fclose(f);
        printf("[session] session.bin has an old or unknown format -- no session\n");
        return false;
    }
    uint32_t n = static_cast<uint32_t>(len_bytes[0])
               | (static_cast<uint32_t>(len_bytes[1]) << 8)
               | (static_cast<uint32_t>(len_bytes[2]) << 16)
               | (static_cast<uint32_t>(len_bytes[3]) << 24);
    if (n < 4 || n > MAX_PAYLOAD) {
        fclose(f);
        printf("[session] session.bin has a bad length (%u) -- no session\n", (unsigned)n);
        return false;
    }
    std::vector<uint8_t> payload(n);
    size_t got = fread(&payload[0], 1, n, f);
    fclose(f);
    if (got != n) {
        printf("[session] session.bin truncated (%zu/%u bytes) -- no session\n", got, (unsigned)n);
        return false;
    }
    if (!apply_device_keystream(&payload[0], payload.size()) ||
        memcmp(&payload[0], PAYLOAD_TAG, 4) != 0) {
        secure_clear(&payload[0], payload.size());
        printf("[session] session.bin unreadable (corrupt or another device) -- no session\n");
        return false;
    }
    pass_out.assign(reinterpret_cast<const char*>(&payload[4]), payload.size() - 4);
    secure_clear(&payload[0], payload.size());
    printf("[session] session.bin loaded (password %s)\n", pass_out.empty() ? "empty" : "set");
    return true;
}

bool session_store_exists() {
    FILE* f = fopen(SESSION_STORE_PATH, "rb");
    if (!f) return false;
    fseek(f, 0, SEEK_END);
    long sz = ftell(f);
    fclose(f);
    return sz > 8;
}

void session_store_clear() {
    FILE* f = fopen(SESSION_STORE_PATH, "rb");
    if (f) {
        fseek(f, 0, SEEK_END);
        long sz = ftell(f);
        fclose(f);
        if (sz > 0) {
            f = fopen(SESSION_STORE_PATH, "wb");
            if (f) {
                uint8_t zeros[256];
                memset(zeros, 0, sizeof(zeros));
                long written = 0;
                while (written < sz) {
                    size_t chunk = (sz - written > 256) ? 256 : static_cast<size_t>(sz - written);
                    fwrite(zeros, 1, chunk, f);
                    written += static_cast<long>(chunk);
                }
                fclose(f);
            }
        }
    }
    remove(SESSION_STORE_PATH);
}

void session_drop_login(std::string& dav_user, std::string& dav_pass) {
    session_store_clear();
    zeroize_string(dav_pass);
    zeroize_string(dav_user);
    printf("[session] login dropped: session.bin cleared, webdav creds wiped\n");
}

bool persist_session(const std::string& webdav_pass) {
    bool ok = session_store_save(webdav_pass);
    printf("[session] persist session.bin: %s\n", ok ? "saved" : "FAILED");
    return ok;
}
