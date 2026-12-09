/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#pragma once

#include <string>
#include <utility>
#include <unwindstack/Demangle.h>
#include <unwindstack/MapInfo.h>
#include <unwindstack/Unwinder.h>

namespace unwindstack::native_trace {

// Shared by deferred frames in the same capture of this mapping.
struct DeferredMap {
  uint64_t start;
  uint64_t elf_start_offset;
  SharedString full_name;
  SharedString build_id;
};

// Captured frame facts. No MapInfo, Elf, process-memory reader or parser cache
// survives capture. For a pinned immutable file, names/text are materialized
// once by the containing Capture before any borrowed frame is exposed.
struct SavedFrame {
  uint64_t pc;
  uint64_t rel_pc;
  uint64_t sp;
  uint64_t function_offset;
  SharedString function_name;
  SharedString map_name;
  bool has_map;
  std::string formatted;
  size_t symbol_source = SIZE_MAX;
  size_t number;
  ArchEnum arch;
  size_t deferred_map = SIZE_MAX;

  SavedFrame(FrameData frame, ArchEnum isa, bool deferred = false)
      : pc(frame.pc), rel_pc(frame.rel_pc), sp(frame.sp),
        function_offset(frame.function_offset), has_map(frame.map_info != nullptr),
        number(frame.num), arch(isa) {
    frame.function_name = DemangleNameIfNeeded(frame.function_name);
    if (!deferred) formatted = Unwinder::FormatFrame(arch, frame, true);
    function_name = std::move(frame.function_name);
    if (has_map) map_name = frame.map_info->name();
  }

  SavedFrame(size_t num, uint64_t pc, uint64_t rel_pc, uint64_t sp, ArchEnum isa,
             SharedString name)
      : pc(pc), rel_pc(rel_pc), sp(sp), function_offset(0), map_name(std::move(name)),
        has_map(true), number(num), arch(isa) {}

  void Materialize(const DeferredMap& map) {
    FrameData frame{};
    frame.num = number;
    frame.pc = pc;
    frame.rel_pc = rel_pc;
    frame.sp = sp;
    frame.function_name = function_name = DemangleNameIfNeeded(function_name);
    frame.function_offset = function_offset;
    frame.map_info = std::make_shared<MapInfo>(map.start, map.start, 0, 0, map.full_name);
    frame.map_info->set_elf_start_offset(map.elf_start_offset);
    frame.map_info->SetBuildID(std::string(static_cast<std::string_view>(map.build_id)));
    formatted = Unwinder::FormatFrame(arch, frame, true);
  }
};

}  // namespace unwindstack::native_trace
