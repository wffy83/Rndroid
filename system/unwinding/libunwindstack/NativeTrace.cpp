/* Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy at http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software distributed under the
 * License is distributed on an "AS IS" BASIS, WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND.
 * See the License for the specific language governing permissions and limitations.
 */
#include <unwindstack/NativeTrace.h>
#include "NativeTraceData.h"
#include "NativeTraceMaps.h"
#include <algorithm>
#include <array>
#include <cerrno>
#include <fcntl.h>
#include <limits>
#include <link.h>
#include <atomic>
#include <memory>
#include <mutex>
#include <new>
#include <string_view>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <sys/mman.h>
#include <unistd.h>
#include <unwind.h>
#include <android-base/unique_fd.h>
#include <procinfo/process_map.h>
#include <unwindstack/Elf.h>
#include <unwindstack/Error.h>
#include <unwindstack/MapInfo.h>
#include <unwindstack/Maps.h>
#include <unwindstack/Memory.h>
#include <unwindstack/Regs.h>
#include <unwindstack/RegsGetLocal.h>
#include <unwindstack/Unwinder.h>

namespace {
struct LoadedCode {
    uint64_t base;
    const void* phdr;
    uint64_t unloads;
    bool operator==(const LoadedCode& other) const {
        return base == other.base && phdr == other.phdr && unloads == other.unloads;
    }
};
struct CodeMap {
    LoadedCode image;
    uint64_t start, end, relative_start;
    unwindstack::SharedString name, build_id;
    // A platform unwind can report END_OF_STACK when unwind information is
    // missing too. Accept only endpoints previously reached by the original
    // unwinder without an error; all other stops retain that full backend.
    std::vector<uint64_t> ends;
};
struct SymbolFile {
    android::base::unique_fd fd;
    std::array<uint64_t, 5> identity;
    // Only immutable numeric/code facts, never MapInfo, Elf or unwind tables.
    // Protected by FileIndex::mutex and retired with the last original FD.
    mutable std::vector<CodeMap> code;
};
struct FileIndex {
    std::mutex mutex;
    std::vector<std::weak_ptr<const SymbolFile>> files;
};
FileIndex& Files() {
    static FileIndex index;
    return index;
}
struct LoadedSegment { uint64_t start, end; LoadedCode image; };
struct LoadedImages {
    std::vector<LoadedSegment> segments;
    bool valid = true;
    LoadedImages() {
#if defined(__x86_64__) || defined(__i386__)
        dl_iterate_phdr([](dl_phdr_info* info, size_t size, void* context) {
            auto& images = *static_cast<LoadedImages*>(context);
            if (size < offsetof(dl_phdr_info, dlpi_subs) + sizeof(info->dlpi_subs)) {
                images.valid = false;
                return 1;
            }
            for (size_t i = 0; i < info->dlpi_phnum; ++i) {
                const auto& phdr = info->dlpi_phdr[i];
                if (phdr.p_type != PT_LOAD || !(phdr.p_flags & PF_X)) continue;
                const uint64_t start = info->dlpi_addr + phdr.p_vaddr;
                if (start > UINT64_MAX - phdr.p_memsz) continue;
                images.segments.push_back({start, start + phdr.p_memsz,
                    {info->dlpi_addr, info->dlpi_phdr, info->dlpi_subs}});
            }
            return 0;
        }, this);
        if (valid) {
            std::sort(segments.begin(), segments.end(),
                      [](const auto& a, const auto& b) { return a.start < b.start; });
            // Ambiguous executable intervals use the original full unwinder.
            valid = std::adjacent_find(segments.begin(), segments.end(),
                [](const auto& a, const auto& b) { return a.end > b.start; }) == segments.end();
        }
#else
        valid = false;
#endif
        // The loader callback takes no FileIndex lock. Conversely no index
        // operation calls the loader: there is no new lock-order edge.
    }
    const LoadedCode* Find(uint64_t pc) const {
        if (!valid) return nullptr;
        auto it = std::upper_bound(segments.begin(), segments.end(), pc,
            [](uint64_t address, const auto& segment) { return address < segment.start; });
        if (it == segments.begin()) return nullptr;
        --it;
        return pc < it->end ? &it->image : nullptr;
    }
};
struct SymbolSource {
    std::shared_ptr<const SymbolFile> file;
    uint64_t offset;
    // Immutable metadata survives symbol readout without retaining its FD,
    // parser or symbol index. Raw readers never touch the mutable file lease.
    std::array<uint64_t, 5> identity;
};

void ResolveFunction(unwindstack::Elf& elf, bool valid, uint32_t arch, uint64_t pc,
                     unwindstack::SharedString* name, uint64_t* offset);

// Captures independently own the original immutable file, but don't each need
// another open file description. This non-owning index contains no ELF state,
// names or decompressed data; the last capture closes the file immediately.
std::shared_ptr<const SymbolFile> ShareSymbolFile(android::base::unique_fd fd,
                                                 const struct stat& stat) {
    auto& index = Files();
    std::lock_guard lock(index.mutex);
    auto& files = index.files;
    files.erase(std::remove_if(files.begin(), files.end(),
        [](const auto& file) { return file.expired(); }), files.end());
    const std::array<uint64_t, 5> identity{uint64_t(stat.st_dev), uint64_t(stat.st_ino),
        uint64_t(stat.st_size), uint64_t(stat.st_ctim.tv_sec), uint64_t(stat.st_ctim.tv_nsec)};
    for (const auto& weak : files) {
        auto file = weak.lock();
        if (file && file->identity == identity) return file;
    }
    auto file = std::make_shared<const SymbolFile>(SymbolFile{
        std::move(fd), identity, {}});
    files.push_back(file);
    return file;
}
struct Capture {
    std::vector<unwindstack::native_trace::SavedFrame> frames;
    std::vector<unwindstack::native_trace::DeferredMap> deferred_maps;
    std::vector<SymbolSource> sources;
    unwindstack::ErrorData error{unwindstack::ERROR_NONE, 0};
    std::atomic<size_t> references{1};
    std::mutex readout_mutex;
    std::atomic<bool> materialized{false};

    size_t AddSource(std::shared_ptr<const SymbolFile> file, uint64_t offset) {
        for (size_t i = 0; i < sources.size(); ++i) {
            if (sources[i].file == file && sources[i].offset == offset) return i;
        }
        sources.push_back({file, offset, file->identity});
        return sources.size() - 1;
    }

    size_t FindDeferredMap(uint64_t start) const {
        // A start address identifies a mapping within this capture.
        for (size_t i = 0; i < deferred_maps.size(); ++i) {
            if (deferred_maps[i].start == start) return i;
        }
        return SIZE_MAX;
    }

    size_t AddDeferredMap(unwindstack::MapInfo& map) {
        const size_t existing = FindDeferredMap(map.start());
        if (existing != SIZE_MAX) return existing;
        deferred_maps.push_back({map.start(), map.elf_start_offset(),
                                 map.GetFullName(), map.GetBuildID()});
        return deferred_maps.size() - 1;
    }

    size_t AddKnownDeferredMap(uint64_t start, const unwindstack::SharedString& name,
                               const unwindstack::SharedString& build_id) {
        const size_t existing = FindDeferredMap(start);
        if (existing != SIZE_MAX) return existing;
        // The known-code path admits whole-file mappings only. Keep the
        // already shared name and build ID of the pinned original file.
        deferred_maps.push_back({start, 0, name, build_id});
        return deferred_maps.size() - 1;
    }

    size_t PinImmutableFile(const std::shared_ptr<unwindstack::MapInfo>& map, ino_t inode) {
        if (!map || inode == 0 || map->memory_backed_elf() ||
            (map->flags() & unwindstack::MAPS_FLAGS_JIT_SYMFILE_MAP)) return SIZE_MAX;
        android::base::unique_fd fd(open(map->name().c_str(), O_RDONLY | O_CLOEXEC));
        struct stat stat{};
        struct statvfs fs{};
        if (fd < 0 || fstat(fd, &stat) != 0 || stat.st_ino != inode ||
            !S_ISREG(stat.st_mode) || fstatvfs(fd, &fs) != 0 || !(fs.f_flag & ST_RDONLY))
            return SIZE_MAX;
        return AddSource(ShareSymbolFile(std::move(fd), stat), map->elf_start_offset());
    }

    void Materialize() {
        if (materialized.load(std::memory_order_acquire)) return;
        std::lock_guard lock(readout_mutex);
        if (materialized.load(std::memory_order_relaxed)) return;
            for (size_t i = 0; i < sources.size(); ++i) {
                // Resolve from the pinned original read-only file, never a new
                // pathname mapping or the current thread's stack. The ELF and
                // its decompression/symbol indexes are local to this read.
                auto memory = unwindstack::Memory::CreateFileMemory(
                    "/proc/self/fd/" + std::to_string(sources[i].file->fd.get()), sources[i].offset);
                unwindstack::Elf elf(memory.release());
                const bool valid = elf.Init(false);
                for (auto& frame : frames) {
                    if (frame.symbol_source != i) continue;
                    ResolveFunction(elf, valid, frame.arch, frame.rel_pc,
                                    &frame.function_name, &frame.function_offset);
                    frame.Materialize(deferred_maps[frame.deferred_map]);
                }
                sources[i].file.reset();
            }
            // No global cache or persistent ELF working set. Unread traces
            // release these descriptors directly with their last array lease.
            // Keep only the immutable numeric identities in this fixed vector.
            // No reader races with clearing/reallocating the source directory.
        std::vector<unwindstack::native_trace::DeferredMap>().swap(deferred_maps);
        materialized.store(true, std::memory_order_release);
    }
};

void RememberCodeMap(const std::shared_ptr<const SymbolFile>& file,
                     const unwindstack::FrameData& frame, const LoadedImages& images,
                     bool complete_end) {
    const auto* image = images.Find(frame.pc);
    const auto& map = frame.map_info;
    // Embedded ELFs, mutable/anonymous code and unknown mappings keep the full
    // original snapshot. A loaded image is not itself proof of immutability.
    if (!image || !map || !(map->flags() & PROT_EXEC) || map->elf_start_offset() != 0 ||
        map->GetFullName() != map->name().c_str() || frame.pc < map->start() || frame.pc >= map->end() ||
        frame.rel_pc < frame.pc - map->start()) return;
    const auto relative_start = frame.rel_pc - (frame.pc - map->start());
    auto& index = Files();
    std::lock_guard lock(index.mutex);
    auto& code = file->code;
    code.erase(std::remove_if(code.begin(), code.end(), [&](const auto& entry) {
        return entry.image.unloads != image->unloads;
    }), code.end());
    auto found = std::find_if(code.begin(), code.end(), [&](const auto& entry) {
        return entry.image == *image && entry.start == map->start() &&
            entry.end == map->end() && entry.relative_start == relative_start;
    });
    if (found == code.end()) {
        code.push_back({*image, map->start(), map->end(), relative_start,
            map->name(), map->GetBuildID(), {}});
        found = code.end() - 1;
    }
    if (complete_end && std::find(found->ends.begin(), found->ends.end(), frame.pc) == found->ends.end())
        found->ends.push_back(frame.pc);
}

struct RawFrame { uint64_t pc, sp; };
#if defined(__x86_64__) || defined(__i386__)
_Unwind_Reason_Code CollectRawFrame(_Unwind_Context* context, void* value) {
    auto& frames = *static_cast<std::vector<RawFrame>*>(value);
    int before_instruction = 0;
    uint64_t pc = _Unwind_GetIPInfo(context, &before_instruction), sp = _Unwind_GetCFA(context);
    // Signal restoration and its PC adjustment stay with the original backend.
    if (before_instruction) return _URC_FATAL_PHASE1_ERROR;
    if (pc == 0) return _URC_END_OF_STACK;
    // As in the original unwinder, the current frame is not a return address.
    // Subsequent x86 return addresses are adjusted into the calling instruction.
    if (!frames.empty()) --pc;
    if (!frames.empty() && frames.back().pc == pc && frames.back().sp == sp)
        return _URC_FATAL_PHASE1_ERROR;
    frames.push_back({pc, sp});
    return _URC_NO_REASON;
}
#endif

bool CaptureKnownCode(Capture& capture, const std::vector<RawFrame>& frames,
                      const LoadedImages& images, unwindstack::ArchEnum arch) {
    if (frames.empty()) return false;
    struct Query {
        uint64_t pc;
        const LoadedCode* image;
        size_t frame;
    };
    std::vector<Query> queries;
    queries.reserve(frames.size());
    for (size_t i = 0; i < frames.size(); ++i) {
        const auto* image = images.Find(frames[i].pc);
        if (!image) return false;
        queries.push_back({frames[i].pc, image, i});
    }
    std::sort(queries.begin(), queries.end(),
              [](const auto& a, const auto& b) { return a.pc < b.pc; });

    struct Location {
        std::shared_ptr<const SymbolFile> file;
        uint64_t start, relative_start;
        unwindstack::SharedString name, build_id;
        bool complete_end;
    };
    std::vector<Location> locations(frames.size());
    size_t unmatched = frames.size();
    {
        auto& index = Files();
        std::lock_guard lock(index.mutex);
        index.files.erase(std::remove_if(index.files.begin(), index.files.end(),
            [](const auto& file) { return file.expired(); }), index.files.end());
        // Walk each pinned file once. Address order restricts each mapping to
        // the frames it can cover. First matching file and capture order both
        // follow the original lookup, including overlapping remembered maps.
        for (const auto& weak : index.files) {
            auto file = weak.lock();
            if (!file) continue;
            for (const auto& code : file->code) {
                auto query = std::lower_bound(queries.begin(), queries.end(), code.start,
                    [](const auto& frame, uint64_t start) { return frame.pc < start; });
                for (; query != queries.end() && query->pc < code.end; ++query) {
                    auto& location = locations[query->frame];
                    if (location.file || !(code.image == *query->image)) continue;
                    location = {file, code.start, code.relative_start, code.name, code.build_id,
                        std::find(code.ends.begin(), code.ends.end(), query->pc) != code.ends.end()};
                    --unmatched;
                }
                if (unmatched == 0) break;
            }
            if (unmatched == 0) break;
        }
    }
    if (unmatched != 0 || !locations.back().complete_end) return false;
    // Each saved trace still owns the original immutable files. The weak index
    // cannot keep files, maps, names or decoding state alive after their owner.
    capture.frames.reserve(frames.size());
    for (size_t i = 0; i < frames.size(); ++i) {
        const auto& location = locations[i];
        const auto& frame = frames[i];
        const uint64_t rel_pc = location.relative_start + frame.pc - location.start;
        auto& saved = capture.frames.emplace_back(i, frame.pc, rel_pc, frame.sp, arch, location.name);
        saved.symbol_source = capture.AddSource(location.file, 0);
        saved.deferred_map = capture.AddKnownDeferredMap(location.start, location.name,
                                                        location.build_id);
    }
    return true;
}

struct Trace {
    Capture* capture;
    size_t begin = 0;
    size_t length = 0;
    explicit Trace(Capture* value) : capture(value) {}
    ~Trace() {
        if (capture->references.fetch_sub(1, std::memory_order_acq_rel) == 1) delete capture;
    }
};

struct Snapshot {
    struct Names { unwindstack::SharedString map, function; };
    uint32_t arch = unwindstack::Regs::CurrentArch();
    std::vector<NativeTraceSnapshotFrame> frames;
    std::vector<NativeTraceSnapshotFile> files;
    std::vector<Names> names;
    std::vector<std::shared_ptr<const SymbolFile>> held_files;
    NativeTraceSnapshot View() {
        return {arch, frames.data(), frames.size(), files.data(), files.size(), this};
    }
};

void ResolveFunction(unwindstack::Elf& elf, bool valid, uint32_t arch, uint64_t pc,
                     unwindstack::SharedString* name, uint64_t* offset) {
    if (!valid || elf.arch() != arch || !elf.GetFunctionName(pc, name, offset)) {
        name->clear();
        *offset = 0;
    }
}
}

// ABI-INTEROP: unwindstack::Regs::CurrentArch
extern "C" uint32_t native_stack_trace_current_arch() noexcept {
    return unwindstack::Regs::CurrentArch();
}

// ABI-INTEROP: Throwable_nativeGetStackTrace
extern "C" int32_t native_stack_trace_export_snapshot(const void* raw, size_t skip,
    NativeTraceSnapshot* output) noexcept {
    if (raw == nullptr || output == nullptr) return -EINVAL;
    const auto& trace = *static_cast<const Trace*>(raw);
    if (skip > trace.length) return -EINVAL;
    auto snapshot = std::unique_ptr<Snapshot>(new (std::nothrow) Snapshot);
    if (!snapshot) return -ENOMEM;
    auto& capture = *trace.capture;
    // Snapshot only immutable values/leases while synchronized with the one
    // materializer. Never hold this lock across Rust or user callbacks.
    std::lock_guard lock(capture.readout_mutex);
    const auto count = trace.length - skip;
    snapshot->frames.reserve(count);
    snapshot->names.reserve(count);
    std::vector<int32_t> files(capture.sources.size(), -1);
    for (size_t i = 0; i < count; ++i) {
        const auto& frame = capture.frames[trace.begin + skip + i];
        int32_t file = -1;
        if (frame.symbol_source != SIZE_MAX && capture.sources[frame.symbol_source].file) {
            auto& index = files[frame.symbol_source];
            if (index == -1) {
                if (snapshot->files.size() >= INT32_MAX) return -EOVERFLOW;
                index = static_cast<int32_t>(snapshot->files.size());
                const auto& source = capture.sources[frame.symbol_source];
                snapshot->held_files.push_back(source.file);
                snapshot->files.push_back({source.file->fd.get(), source.offset,
                    {source.identity[0], source.identity[1], source.identity[2],
                     source.identity[3], source.identity[4]}});
            }
            file = index;
        }
        snapshot->names.push_back({frame.map_name,
            file < 0 ? frame.function_name : unwindstack::SharedString()});
        const auto& names = snapshot->names.back();
        snapshot->frames.push_back({frame.rel_pc, file < 0 ? frame.function_offset : 0,
            frame.has_map ? names.map.c_str() : nullptr,
            frame.has_map ? static_cast<std::string_view>(names.map).size() : 0,
            names.function.empty() ? nullptr : names.function.c_str(),
            static_cast<std::string_view>(names.function).size(), file});
    }
    *output = snapshot->View();
    snapshot.release();
    return 0;
}

// ABI-INTEROP: unwindstack::Memory::CreateFileMemory
extern "C" int32_t native_stack_trace_resolve_snapshot(const NativeTraceSnapshot* input,
    NativeTraceSnapshot* output) noexcept {
    if (!input || !output || (input->frame_count && !input->frames) ||
        (input->file_count && !input->files) || input->arch == unwindstack::ARCH_UNKNOWN ||
        input->arch > unwindstack::ARCH_RISCV64 || input->file_count > INT32_MAX) return -EINVAL;
    auto result = std::unique_ptr<Snapshot>(new (std::nothrow) Snapshot);
    if (!result) return -ENOMEM;
    result->arch = input->arch;
    result->frames.reserve(input->frame_count);
    result->names.reserve(input->frame_count);
    for (size_t i = 0; i < input->frame_count; ++i) {
        const auto& frame = input->frames[i];
        if (frame.file_index < -1 || (frame.file_index >= 0 &&
            static_cast<size_t>(frame.file_index) >= input->file_count) ||
            (!frame.map && frame.map_length) || (!frame.function && frame.function_length))
            return -EINVAL;
        result->names.push_back({frame.map ? unwindstack::SharedString(std::string(frame.map, frame.map_length))
                                         : unwindstack::SharedString(),
            frame.function ? unwindstack::SharedString(std::string(frame.function, frame.function_length))
                           : unwindstack::SharedString()});
        auto view = frame;
        const auto& names = result->names.back();
        view.map = frame.map ? names.map.c_str() : nullptr;
        view.function = frame.function ? names.function.c_str() : nullptr;
        view.file_index = -1;
        result->frames.push_back(view);
    }
    for (size_t i = 0; i < input->file_count; ++i) {
        const auto& source = input->files[i];
        struct stat stat{};
        struct statvfs fs{};
        if (source.fd < 0 || fstat(source.fd, &stat) != 0 || fstatvfs(source.fd, &fs) != 0)
            return -EBADF;
        const std::array<uint64_t, 5> identity{uint64_t(stat.st_dev), uint64_t(stat.st_ino),
            uint64_t(stat.st_size), uint64_t(stat.st_ctim.tv_sec), uint64_t(stat.st_ctim.tv_nsec)};
        if (!S_ISREG(stat.st_mode) || !(fs.f_flag & ST_RDONLY) || stat.st_size < 0 ||
            source.elf_start_offset >= uint64_t(stat.st_size) ||
            !std::equal(identity.begin(), identity.end(), std::begin(source.identity))) return -EINVAL;
        auto memory = unwindstack::Memory::CreateFileMemory(
            "/proc/self/fd/" + std::to_string(source.fd), source.elf_start_offset);
        unwindstack::Elf elf(memory.release());
        const bool valid = elf.Init(false);
        for (size_t j = 0; j < input->frame_count; ++j) {
            if (input->frames[j].file_index != static_cast<int32_t>(i)) continue;
            auto& frame = result->frames[j];
            auto& name = result->names[j].function;
            ResolveFunction(elf, valid, input->arch, frame.relative_pc, &name, &frame.function_offset);
            name = unwindstack::DemangleNameIfNeeded(name);
            frame.function = name.empty() ? nullptr : name.c_str();
            frame.function_length = static_cast<std::string_view>(name).size();
        }
    }
    *output = result->View();
    result.release();
    return 0;
}

// ABI-INTEROP: Throwable_nativeGetStackTrace
extern "C" void native_stack_trace_snapshot_release(void* lease) noexcept {
    delete static_cast<Snapshot*>(lease);
}
extern "C" void* native_stack_trace_capture() noexcept {
    auto capture = std::unique_ptr<Capture>(new (std::nothrow) Capture);
    if (!capture) return nullptr;
    auto trace = std::unique_ptr<Trace>(new (std::nothrow) Trace(capture.get()));
    if (!trace) return nullptr;
    auto& data = *capture.release();
    // The platform backend only walks this still-live stack. Promotion requires
    // every PC's original verified read-only file and a previously complete
    // terminal frame. No pathname-only identity, guessed depth or success on an
    // unknown/partial stack. Other architectures retain the existing backend.
    std::vector<RawFrame> raw;
#if defined(__x86_64__) || defined(__i386__)
    raw.reserve(32);
    const auto reason = _Unwind_Backtrace(CollectRawFrame, &raw);
    const bool platform_complete = reason == _URC_END_OF_STACK;
#else
    const bool platform_complete = false;
#endif
    const LoadedImages images;
    if (platform_complete && CaptureKnownCode(data, raw, images, unwindstack::Regs::CurrentArch())) {
        trace->length = data.frames.size();
        return trace.release();
    }
    unwindstack::native_trace::CaptureMaps maps;
    if (!maps.Parse()) {
        data.error.code = unwindstack::ERROR_MAPS_PARSE;
        return trace.release();
    }
    auto memory = unwindstack::Memory::CreateProcessMemoryThreadCached(getpid());
    std::unique_ptr<unwindstack::Regs> regs(unwindstack::Regs::CreateFromLocal());
    if (!regs) {
        data.error.code = unwindstack::ERROR_BAD_ARCH;
        return trace.release();
    }
    // Capture here, while the creating owner's stack is still present. No per-error worker,
    // foreign-thread unwinding or name-derived synthetic frames. The raw backend includes
    // its own capture frames; original construction-frame filtering belongs to its caller.
    unwindstack::RegsGetLocal(regs.get());
    const auto arch = regs->Arch();
    // ART's 256 saved frames are an optimization, NOT a depth limit. Stop at the actual end
    // or an original unwinder failure (including repeated frames), not an arbitrary cap.
    unwindstack::Unwinder unwinder(std::numeric_limits<size_t>::max(), &maps, regs.get(), memory);
    // Native-only capture never configures a DexFiles or JitDebug provider.
    unwinder.SetResolveNames(false);
    unwinder.Unwind();
    data.error = unwinder.LastError();
    auto frames = unwinder.ConsumeFrames();
    data.frames.reserve(frames.size());
    std::vector<std::pair<const unwindstack::MapInfo*, size_t>> pinned_maps;
    for (auto& frame : frames) {
        const auto& map = frame.map_info;
        size_t source = SIZE_MAX;
        if (map) {
            const auto pinned = std::find_if(pinned_maps.begin(), pinned_maps.end(),
                [&](const auto& entry) { return entry.first == map.get(); });
            if (pinned != pinned_maps.end()) source = pinned->second;
            else {
                source = data.PinImmutableFile(map, maps.Inode(map->start()));
                // All frames refer to this same capture's MapInfo and original
                // pinned file. Reopening/stat-ing it per frame adds no facts.
                pinned_maps.emplace_back(map.get(), source);
            }
        }
        if (source == SIZE_MAX && map) {
            // Mutable, anonymous, deleted or unverifiable backing keeps the
            // original eager snapshot; no later read can reinterpret its code.
            auto* elf = map->GetElf(memory, arch);
            const auto pc = map->flags() & unwindstack::MAPS_FLAGS_JIT_SYMFILE_MAP
                ? frame.pc : frame.rel_pc;
            if (!elf->GetFunctionName(pc, &frame.function_name, &frame.function_offset)) {
                frame.function_name.clear();
                frame.function_offset = 0;
            }
        }
        if (source != SIZE_MAX) {
            RememberCodeMap(data.sources[source].file, frame, images,
                data.error.code == unwindstack::ERROR_NONE && data.error.address == 0 &&
                frame.num + 1 == frames.size());
        }
        const size_t deferred_map = source != SIZE_MAX ? data.AddDeferredMap(*map) : SIZE_MAX;
        data.frames.emplace_back(std::move(frame), arch, source != SIZE_MAX);
        data.frames.back().symbol_source = source;
        data.frames.back().deferred_map = deferred_map;
    }
    trace->length = data.frames.size();
    // maps, source FrameData and their ELF readers/caches retire here. A saved
    // trace owns only immutable values, not the unwinder's working state.
    return trace.release();
}
extern "C" NativeStackTraceInfo native_stack_trace_info(const void* raw) noexcept {
    const auto& trace = *static_cast<const Trace*>(raw);
    return {trace.length, static_cast<uint32_t>(trace.capture->error.code), trace.capture->error.address};
}
// Defensive StackTraceElement[] value range, using the original immutable Native
// frame storage. Distinct array leases have no shared mutable array fields. No
// frame reconstruction, symbol guessing or second capture occurs.
// ABI-INTEROP: Throwable_nativeGetStackTrace
extern "C" void* native_stack_trace_copy_range(const void* raw, size_t begin, size_t length) noexcept {
    const auto& source = *static_cast<const Trace*>(raw);
    if (begin > source.length || length > source.length - begin) return nullptr;
    auto result = std::unique_ptr<Trace>(new (std::nothrow) Trace(source.capture));
    if (!result) return nullptr;
    source.capture->references.fetch_add(1, std::memory_order_relaxed);
    result->begin = source.begin + begin;
    result->length = length;
    return result.release();
}
extern "C" bool native_stack_trace_frame(const void* raw, size_t index,
                                           NativeStackTraceFrame* output) noexcept {
    const auto& trace = *static_cast<const Trace*>(raw);
    if (index >= trace.length) return false;
    trace.capture->Materialize();
    const auto& frame = trace.capture->frames[trace.begin + index];
    // Strings belong to this immutable capture, independently of live mappings
    // or parser caches. Their existing borrowed-until-release contract is unchanged.
    *output = {frame.pc, frame.rel_pc, frame.sp, frame.function_offset,
        frame.function_name.c_str(), static_cast<std::string_view>(frame.function_name).size(),
        frame.has_map ? frame.map_name.c_str() : nullptr,
        frame.has_map ? static_cast<std::string_view>(frame.map_name).size() : 0};
    return true;
}
// ABI-INTEROP: Throwable_nativeGetStackTrace
extern "C" bool native_stack_trace_frame_identity(const void* raw, size_t index,
    NativeStackTraceFrameIdentity* output) noexcept {
    const auto& trace = *static_cast<const Trace*>(raw);
    if (index >= trace.length) return false;
    const auto& frame = trace.capture->frames[trace.begin + index];
    if (frame.symbol_source == SIZE_MAX) {
        // These values were snapshotted before mutable/anonymous code could
        // change. Do not call Materialize (which would decode unrelated files).
        *output = {frame.rel_pc, 0, {},
            frame.has_map ? frame.map_name.c_str() : nullptr,
            frame.has_map ? static_cast<std::string_view>(frame.map_name).size() : 0,
            frame.function_offset,
            frame.function_name.empty() ? nullptr : frame.function_name.c_str(),
            static_cast<std::string_view>(frame.function_name).size()};
        return true;
    }
    const auto& source = trace.capture->sources[frame.symbol_source];
    *output = {frame.rel_pc, source.offset,
        {source.identity[0], source.identity[1], source.identity[2],
         source.identity[3], source.identity[4]},
        frame.map_name.c_str(), static_cast<std::string_view>(frame.map_name).size(),
        0, nullptr, 0};
    return true;
}
extern "C" void native_stack_trace_release(void* raw) noexcept {
    delete static_cast<Trace*>(raw);
}
extern "C" bool native_stack_trace_format_frame(const void* raw, size_t index, void* context,
    void (*emit)(void*, const char*, size_t)) noexcept {
    const auto& trace = *static_cast<const Trace*>(raw);
    if (index >= trace.length) return false;
    // The callback may release the original Trace (or reenter with another
    // range). Keep the actual immutable bytes through callback RETURN without
    // an allocating format copy or a lock spanning foreign code.
    auto* capture = trace.capture;
    const size_t position = trace.begin + index;
    capture->references.fetch_add(1, std::memory_order_relaxed);
    Trace keep(capture);
    capture->Materialize();
    const auto& text = capture->frames[position].formatted;
    emit(context, text.data(), text.size());
    return true;
}
