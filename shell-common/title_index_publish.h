#ifndef WAYSTONE_TITLE_INDEX_PUBLISH_H
#define WAYSTONE_TITLE_INDEX_PUBLISH_H

#include <string>
#include <utility>
#include <vector>
#include "net.h"

struct Vault;
typedef Vault WsVault;

// "<TID>\t<name>\n" per title; tabs and line breaks in names become spaces.
std::string title_index_lines(const std::vector<std::pair<std::string, std::string> >& titles);

// PUT this device's sealed title index (title id -> name) at <system>/_titles/<device_id>.json.
// Skipped when identical to the last successful publish of this process. 0 ok, <0 error.
int publish_title_index(const WsVault* vault, const WebDavCfg& dav, const char* system,
                        const std::string& device_id,
                        const std::vector<std::pair<std::string, std::string> >& titles);

#endif
