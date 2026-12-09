/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once

#include <algorithm>
#include <string>
#include <vector>
#include <android-base/file.h>
#include <procinfo/process_map.h>
#include <unwindstack/Maps.h>

namespace unwindstack::native_trace {

// One synchronous capture owns one complete procinfo snapshot. Most mappings
// never participate in its unwind: keep their facts in a contiguous array,
// rather than allocating MapInfo/SharedString/weak links for every mapping.
// Nothing here is shared across captures or retained by saved frames.
class CaptureMaps final : public LocalMaps {
 public:
  bool Parse() override {
    std::string content;
    if (!android::base::ReadFileToString(GetMapsFile(), &content)) return false;
    return ParseBuffer(std::move(content));
  }

  bool ParseBuffer(std::string content) {
    entries_.clear();
    content_ = std::move(content);
    return android::procinfo::ReadMapFileContent(content_.data(),
        [&](uint64_t start, uint64_t end, uint16_t flags, uint64_t offset,
            ino_t inode, const char* name, bool) {
          if (strncmp(name, "/dev/", 5) == 0 && strncmp(name + 5, "ashmem/", 7) != 0)
            flags |= MAPS_FLAGS_DEVICE_MAP;
          entries_.push_back({start, end, offset, inode, flags, name, {}});
        });
  }

  std::shared_ptr<MapInfo> Find(uint64_t pc) override {
    auto it = std::upper_bound(entries_.begin(), entries_.end(), pc,
        [](uint64_t address, const auto& entry) { return address < entry.start; });
    if (it == entries_.begin() || pc >= (--it)->end) return nullptr;
    if (it->map) return it->map;

    const size_t index = it - entries_.begin();
    size_t first = index, last = index;
    if (it->name[0] != '\0') {
      // MapInfo consults neighbours only through Get{Prev,Next}RealMap:
      // those skip blank maps and stop at the first different name. Build
      // exactly that same-file group, including all its ELF segments. Linking
      // real neighbours directly preserves those queries without allocating
      // the skipped blank entries or unrelated modules.
      for (size_t i = index; i != 0;) {
        --i;
        if (entries_[i].IsBlank()) continue;
        if (strcmp(entries_[i].name, it->name) != 0) break;
        first = i;
      }
      for (size_t i = index + 1; i < entries_.size(); ++i) {
        if (entries_[i].IsBlank()) continue;
        if (strcmp(entries_[i].name, it->name) != 0) break;
        last = i;
      }
    }
    SharedString name(it->name);
    std::shared_ptr<MapInfo> previous;
    for (size_t i = first; i <= last; ++i) {
      auto& entry = entries_[i];
      if (i != index && entry.IsBlank()) continue;
      entry.map = MapInfo::Create(previous, entry.start, entry.end, entry.offset,
                                 entry.flags, name);
      previous = entry.map;
    }
    return it->map;
  }

  ino_t Inode(uint64_t start) const {
    auto it = std::lower_bound(entries_.begin(), entries_.end(), start,
        [](const auto& entry, uint64_t address) { return entry.start < address; });
    return it != entries_.end() && it->start == start ? it->inode : 0;
  }

 private:
  struct Entry {
    uint64_t start, end, offset;
    ino_t inode;
    uint16_t flags;
    const char* name;
    std::shared_ptr<MapInfo> map;
    bool IsBlank() const { return offset == 0 && flags == 0 && name[0] == '\0'; }
  };
  std::string content_;
  std::vector<Entry> entries_;
};

}  // namespace unwindstack::native_trace
