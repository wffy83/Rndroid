/* Copyright (C) 2026 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#include <algorithm>
#include <cerrno>
#include <cstddef>
#include <dirent.h>
#include <fcntl.h>
#include <memory>
#include <iterator>
#include <string>
#include <thread>
#include <gtest/gtest.h>
#include <android-base/file.h>
#include <unwindstack/NativeTrace.h>
#include <unwindstack/Unwinder.h>
#include <unwindstack/Memory.h>
#include <unwindstack/Regs.h>
#if defined(__ANDROID__) && (defined(__x86_64__) || defined(__i386__))
#include <dlfcn.h>
#include <linux/filter.h>
#include <linux/seccomp.h>
#include <signal.h>
#include <sys/prctl.h>
#include <sys/statvfs.h>
#include <sys/syscall.h>
#include <ucontext.h>
#endif
#include "../NativeTraceMaps.h"

namespace unwindstack {
namespace {

static void ExpectSameMap(const std::shared_ptr<MapInfo>& expected,
                          const std::shared_ptr<MapInfo>& actual) {
  ASSERT_EQ(expected == nullptr, actual == nullptr);
  if (!expected) return;
  EXPECT_EQ(expected->start(), actual->start());
  EXPECT_EQ(expected->end(), actual->end());
  EXPECT_EQ(expected->offset(), actual->offset());
  EXPECT_EQ(expected->flags(), actual->flags());
  EXPECT_EQ(expected->name(), actual->name());
}

TEST(NativeTraceTest, CompactMapsPreserveOriginalLookupAndRealNeighbours) {
  const std::string text =
      "1000-2000 r--p 00000000 00:01 123 /original.so\n"
      "2000-3000 ---p 00000000 00:00 0\n"
      "3000-4000 r-xp 00001000 00:01 123 /original.so\n"
      "4000-5000 rw-p 00002000 00:01 123 /original.so\n"
      "5000-6000 rw-p 00000000 00:00 0\n"
      "6000-7000 r-xp 00003000 00:01 123 /original.so\n"
      "8000-9000 r-xp 00000000 00:01 456 /different.so\n"
      "9000-a000 ---p 00000000 00:00 0\n"
      "a000-b000 r--s 00000000 00:01 789 /dev/ashmem/original\n"
      "b000-c000 rw-s 00000000 00:01 999 /dev/original\n";
  BufferMaps original(text.c_str());
  native_trace::CaptureMaps compact;
  ASSERT_TRUE(original.Parse());
  ASSERT_TRUE(compact.ParseBuffer(text));
  for (uint64_t pc : {0x3100, 0x6100, 0x5100, 0x1100, 0x2100, 0xb100,
                     0xa100, 0x8100, 0x9100, 0x4100, 0, 0x7000, 0xc000}) {
    const auto expected = original.Find(pc), actual = compact.Find(pc);
    ExpectSameMap(expected, actual);
    if (expected && actual) {
      ExpectSameMap(expected->GetPrevRealMap(), actual->GetPrevRealMap());
      ExpectSameMap(expected->GetNextRealMap(), actual->GetNextRealMap());
      EXPECT_EQ(actual.get(), compact.Find(pc).get());
    }
  }
  EXPECT_EQ(123U, compact.Inode(0x3000));
  EXPECT_EQ(0U, compact.Inode(0x3001));
}

TEST(NativeTraceTest, CompactMapNamesOutliveSnapshotAndLastMapReleaseRetires) {
  std::shared_ptr<MapInfo> map;
  {
    native_trace::CaptureMaps compact;
    ASSERT_TRUE(compact.ParseBuffer("1000-2000 r-xp 00000000 00:01 123 /original.so\n"));
    map = compact.Find(0x1234);
  }
  ASSERT_NE(nullptr, map);
  EXPECT_EQ("/original.so", std::string(map->name().c_str()));
  std::weak_ptr<MapInfo> weak = map;
  map.reset();
  EXPECT_TRUE(weak.expired());
}

TEST(NativeTraceTest, CompactMapParseErrorPreservesOriginalParsedPrefix) {
  const std::string text = "1000-2000 r-xp 00000000 00:01 123 /original.so\ninvalid\n";
  BufferMaps original(text.c_str());
  native_trace::CaptureMaps compact;
  EXPECT_FALSE(original.Parse());
  EXPECT_FALSE(compact.ParseBuffer(text));
  ExpectSameMap(original.Find(0x1234), compact.Find(0x1234));
  EXPECT_EQ(nullptr, compact.Find(0x2000));
}

static size_t OpenDescriptors() {
  size_t count = 0;
  DIR* dir = opendir("/proc/self/fd");
  if (dir == nullptr) return 0;
  while (readdir(dir) != nullptr) ++count;
  closedir(dir);
  return count;
}

TEST(NativeTraceTest, UnreadArrayRangeReleasesCapturedFiles) {
  // Retire first-use unwinder/library initialization before counting resources.
  native_stack_trace_release(native_stack_trace_capture());
  const auto before = OpenDescriptors();
  ASSERT_GT(before, 0U);
  auto* original = native_stack_trace_capture();
  ASSERT_NE(nullptr, original);
  auto* range = native_stack_trace_copy_range(original, 0, native_stack_trace_info(original).count);
  ASSERT_NE(nullptr, range);
  const auto held = OpenDescriptors();
  native_stack_trace_release(original);
  EXPECT_EQ(held, OpenDescriptors());
  native_stack_trace_release(range);
  EXPECT_EQ(before, OpenDescriptors());
}

TEST(NativeTraceTest, ConcurrentReadersObserveOneStableMaterialization) {
  auto* trace = native_stack_trace_capture();
  ASSERT_NE(nullptr, trace);
  ASSERT_GT(native_stack_trace_info(trace).count, 0U);
  NativeStackTraceFrame first{}, second{};
  size_t identity_index = SIZE_MAX;
  NativeStackTraceFrameIdentity identity{};
  for (size_t i = 0; i < native_stack_trace_info(trace).count; ++i) {
    if (native_stack_trace_frame_identity(trace, i, &identity)) { identity_index = i; break; }
  }
  std::thread a([&] { EXPECT_TRUE(native_stack_trace_frame(trace, 0, &first)); });
  std::thread b([&] { EXPECT_TRUE(native_stack_trace_frame(trace, 0, &second)); });
  std::thread raw([&] {
    if (identity_index == SIZE_MAX) return;
    for (size_t i = 0; i < 100; ++i) {
      NativeStackTraceFrameIdentity current{};
      ASSERT_TRUE(native_stack_trace_frame_identity(trace, identity_index, &current));
      EXPECT_EQ(identity.relative_pc, current.relative_pc);
      EXPECT_TRUE(std::equal(std::begin(identity.file_identity), std::end(identity.file_identity),
                            std::begin(current.file_identity)));
      NativeTraceSnapshot snapshot{};
      ASSERT_EQ(0, native_stack_trace_export_snapshot(trace, 0, &snapshot));
      for (size_t j = 0; j < snapshot.file_count; ++j) EXPECT_GE(fcntl(snapshot.files[j].fd, F_GETFD), 0);
      native_stack_trace_snapshot_release(snapshot.lease);
    }
  });
  a.join();
  b.join();
  raw.join();
  EXPECT_EQ(first.pc, second.pc);
  EXPECT_EQ(first.function, second.function);
  EXPECT_EQ(first.function_length, second.function_length);
  native_stack_trace_release(trace);
}

TEST(NativeTraceTest, DeferredReportOutlivesProducerAndReleasesEveryFile) {
  native_stack_trace_release(native_stack_trace_capture());
  const auto before = OpenDescriptors();
  auto* trace = native_stack_trace_capture();
  ASSERT_NE(nullptr, trace);
  NativeTraceSnapshot saved{};
  ASSERT_EQ(0, native_stack_trace_export_snapshot(trace, 0, &saved));
  const auto held = OpenDescriptors();
  std::vector<std::pair<std::string, uint64_t>> expected;
  for (size_t i = 0; i < saved.frame_count; ++i) {
    NativeStackTraceFrame frame{};
    ASSERT_TRUE(native_stack_trace_frame(trace, i, &frame));
    expected.emplace_back(std::string(frame.function, frame.function_length), frame.function_offset);
  }
  native_stack_trace_release(trace);
  EXPECT_EQ(held, OpenDescriptors());
  NativeTraceSnapshot decoded{};
  ASSERT_EQ(0, native_stack_trace_resolve_snapshot(&saved, &decoded));
  ASSERT_EQ(expected.size(), decoded.frame_count);
  for (size_t i = 0; i < decoded.frame_count; ++i) {
    const auto& frame = decoded.frames[i];
    EXPECT_EQ(expected[i].first, std::string(frame.function ? frame.function : "", frame.function_length));
    EXPECT_EQ(expected[i].second, frame.function_offset);
  }
  if (saved.file_count) {
    auto files = std::vector<NativeTraceSnapshotFile>(saved.files, saved.files + saved.file_count);
    files[0].identity[1] ^= 1;
    auto invalid = saved;
    invalid.files = files.data();
    NativeTraceSnapshot refused{};
    EXPECT_NE(0, native_stack_trace_resolve_snapshot(&invalid, &refused));
    EXPECT_EQ(nullptr, refused.lease);
  }
  native_stack_trace_snapshot_release(saved.lease);
  EXPECT_EQ(before, OpenDescriptors());
  // Decoded values are independent of the source and its now-closed FDs.
  ASSERT_EQ(expected.size(), decoded.frame_count);
  native_stack_trace_snapshot_release(decoded.lease);
  EXPECT_EQ(before, OpenDescriptors());
}

TEST(NativeTraceTest, RawIdentityDoesNotResolveAndSurvivesFileRetirement) {
  native_stack_trace_release(native_stack_trace_capture());
  const auto before = OpenDescriptors();
  auto* trace = native_stack_trace_capture();
  ASSERT_NE(nullptr, trace);
  const auto held = OpenDescriptors();
  size_t index = SIZE_MAX;
  NativeStackTraceFrameIdentity original{};
  for (size_t i = 0; i < native_stack_trace_info(trace).count; ++i) {
    NativeStackTraceFrameIdentity raw{};
    ASSERT_TRUE(native_stack_trace_frame_identity(trace, i, &raw));
    EXPECT_EQ(held, OpenDescriptors());
    if (index == SIZE_MAX && raw.file_identity[1] != 0) { index = i; original = raw; }
  }
#if defined(__ANDROID__)
  EXPECT_NE(SIZE_MAX, index);
  EXPECT_GT(held, before);
#endif
  EXPECT_EQ(held, OpenDescriptors()); // Reading identities does not materialize names/close files.
  if (index != SIZE_MAX) {
    const std::string map(original.map, original.map_length);
    NativeStackTraceFrame named{};
    EXPECT_TRUE(native_stack_trace_frame(trace, index, &named));
    EXPECT_EQ(before, OpenDescriptors());
    NativeStackTraceFrameIdentity retired{};
    ASSERT_TRUE(native_stack_trace_frame_identity(trace, index, &retired));
    EXPECT_EQ(original.relative_pc, retired.relative_pc);
    EXPECT_EQ(original.elf_start_offset, retired.elf_start_offset);
    EXPECT_EQ(map, std::string(retired.map, retired.map_length));
    EXPECT_TRUE(std::equal(std::begin(original.file_identity), std::end(original.file_identity),
                          std::begin(retired.file_identity)));
  }
  EXPECT_FALSE(native_stack_trace_frame_identity(trace, native_stack_trace_info(trace).count,
                                                &original));
  native_stack_trace_release(trace);
  EXPECT_EQ(before, OpenDescriptors());
}

TEST(NativeTraceTest, IndependentCapturesShareFilesUntilTheirLastRelease) {
  native_stack_trace_release(native_stack_trace_capture());
  const auto before = OpenDescriptors();
  ASSERT_GT(before, 0U);
  auto* first = native_stack_trace_capture();
  ASSERT_NE(nullptr, first);
  const auto held = OpenDescriptors();
#if defined(__ANDROID__)
  // Device libc is on the actual read-only APEX: exercise lazy file ownership,
  // rather than passing only through the host's writable-file fallback.
  EXPECT_GT(held, before);
#endif
  auto* second = native_stack_trace_capture();
  ASSERT_NE(nullptr, second);
  EXPECT_EQ(held, OpenDescriptors());
  native_stack_trace_release(first);
  EXPECT_EQ(held, OpenDescriptors());
  NativeStackTraceFrame frame{};
  EXPECT_TRUE(native_stack_trace_frame(second, 0, &frame));
  EXPECT_EQ(before, OpenDescriptors()); // Materialization retires file ownership too.
  native_stack_trace_release(second);
  EXPECT_EQ(before, OpenDescriptors());
}

static void Append(void* context, const char* text, size_t length) {
  static_cast<std::string*>(context)->append(text, length);
}

TEST(NativeTraceTest, IndependentRangeSurvivesOriginalRelease) {
  void* original = native_stack_trace_capture();
  ASSERT_NE(nullptr, original);
  const auto info = native_stack_trace_info(original);
  ASSERT_GT(info.count, 0U);
  NativeStackTraceFrame before{};
  ASSERT_TRUE(native_stack_trace_frame(original, 0, &before));
  const std::string function(before.function, before.function_length);
  const std::string map = before.map ? std::string(before.map, before.map_length) : "";
  std::string text;
  ASSERT_TRUE(native_stack_trace_format_frame(original, 0, &text, Append));
  void* range = native_stack_trace_copy_range(original, 0, std::min(info.count, size_t{3}));
  ASSERT_NE(nullptr, range);
  EXPECT_EQ(nullptr, native_stack_trace_copy_range(original, info.count + 1, 0));
  native_stack_trace_release(original);
  NativeStackTraceFrame after{};
  ASSERT_TRUE(native_stack_trace_frame(range, 0, &after));
  EXPECT_EQ(before.pc, after.pc);
  EXPECT_EQ(before.relative_pc, after.relative_pc);
  EXPECT_EQ(before.sp, after.sp);
  EXPECT_EQ(before.function_offset, after.function_offset);
  EXPECT_EQ(function, std::string(after.function, after.function_length));
  EXPECT_EQ(map, after.map ? std::string(after.map, after.map_length) : "");
  std::string copied;
  EXPECT_TRUE(native_stack_trace_format_frame(range, 0, &copied, Append));
  EXPECT_EQ(text, copied);
  const auto copied_info = native_stack_trace_info(range);
  EXPECT_EQ(info.error, copied_info.error);
  EXPECT_EQ(info.error_address, copied_info.error_address);
  native_stack_trace_release(range);
}

TEST(NativeTraceTest, EmitCanReleaseItsLastTraceBeforeReadingBytes) {
  struct Output { void* trace; std::string text; } output{native_stack_trace_capture(), {}};
  ASSERT_NE(nullptr, output.trace);
  ASSERT_GT(native_stack_trace_info(output.trace).count, 0U);
  std::string expected;
  ASSERT_TRUE(native_stack_trace_format_frame(output.trace, 0, &expected, Append));
  EXPECT_TRUE(native_stack_trace_format_frame(output.trace, 0, &output,
      [](void* context, const char* bytes, size_t length) {
        auto& out = *static_cast<Output*>(context);
        native_stack_trace_release(out.trace);
        out.trace = nullptr;
        out.text.assign(bytes, length);
      }));
  EXPECT_EQ(nullptr, output.trace);
  EXPECT_EQ(expected, output.text);
}

// Keep an actual caller frame and the same capture call site in both paths.
__attribute__((noinline)) static void* CaptureFromSameCaller() {
  void* trace = native_stack_trace_capture();
  asm volatile("" : "+r"(trace) : : "memory");
  return trace;
}

TEST(NativeTraceTest, WarmCapturePreservesCompleteCallerFramesAndIdentities) {
  using Trace = std::unique_ptr<void, decltype(&native_stack_trace_release)>;
  Trace first(CaptureFromSameCaller(), native_stack_trace_release);
  Trace second(CaptureFromSameCaller(), native_stack_trace_release);
  ASSERT_NE(nullptr, first);
  ASSERT_NE(nullptr, second);
  const auto before = native_stack_trace_info(first.get()), after = native_stack_trace_info(second.get());
  ASSERT_GT(before.count, 3U);
  EXPECT_EQ(before.count, after.count);
  EXPECT_EQ(before.error, after.error);
  EXPECT_EQ(before.error_address, after.error_address);
  // Obtain raw identities before materialization retires the original files.
  for (size_t i = 0; i < std::min(before.count, after.count); ++i) {
    NativeStackTraceFrameIdentity a{}, b{};
    ASSERT_TRUE(native_stack_trace_frame_identity(first.get(), i, &a));
    ASSERT_TRUE(native_stack_trace_frame_identity(second.get(), i, &b));
    EXPECT_EQ(std::string(a.map ? a.map : "", a.map_length),
              std::string(b.map ? b.map : "", b.map_length));
    EXPECT_TRUE(std::equal(std::begin(a.file_identity), std::end(a.file_identity),
                           std::begin(b.file_identity)));
  }
  for (size_t i = 0; i < std::min(before.count, after.count); ++i) {
    NativeStackTraceFrame a{}, b{};
    ASSERT_TRUE(native_stack_trace_frame(first.get(), i, &a));
    ASSERT_TRUE(native_stack_trace_frame(second.get(), i, &b));
    EXPECT_EQ(std::string(a.function ? a.function : "", a.function_length),
              std::string(b.function ? b.function : "", b.function_length));
    EXPECT_NE(0U, b.sp);
  }
}

#if defined(__ANDROID__) && (defined(__x86_64__) || defined(__i386__))
static bool ReadOnlyTestImage() {
  struct statvfs filesystem{};
  return statvfs(android::base::GetExecutablePath().c_str(), &filesystem) == 0 &&
      (filesystem.f_flag & ST_RDONLY);
}

static void DenyOpeningFiles() {
  sock_filter filter[] = {
      BPF_STMT(BPF_LD | BPF_W | BPF_ABS, offsetof(seccomp_data, nr)),
      BPF_JUMP(BPF_JMP | BPF_JEQ | BPF_K, SYS_openat, 0, 1),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EACCES),
      BPF_STMT(BPF_RET | BPF_K, SECCOMP_RET_ALLOW),
  };
  sock_fprog program{static_cast<unsigned short>(std::size(filter)), filter};
  if (prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) ||
      prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER, &program)) _exit(90);
}

TEST(NativeTraceTest, KnownReadOnlyCaptureNeedsNoFileOpening) {
  if (!ReadOnlyTestImage()) GTEST_SKIP() << "Requires a read-only test mount, as in the product";
  using Trace = std::unique_ptr<void, decltype(&native_stack_trace_release)>;
  Trace warm(CaptureFromSameCaller(), native_stack_trace_release);
  ASSERT_NE(nullptr, warm);
  ASSERT_EQ(static_cast<uint32_t>(ERROR_NONE), native_stack_trace_info(warm.get()).error);
  EXPECT_EXIT({
    DenyOpeningFiles();
    Trace next(CaptureFromSameCaller(), native_stack_trace_release);
    if (!next) _exit(91);
    const auto info = native_stack_trace_info(next.get());
    NativeStackTraceFrameIdentity identity{};
    const bool ok = info.count > 3 && info.error == ERROR_NONE &&
        native_stack_trace_frame_identity(next.get(), 0, &identity) && identity.file_identity[1];
    _exit(ok ? 0 : 92);
  }, testing::ExitedWithCode(0), "");
}

TEST(NativeTraceTest, UnloadedImageInvalidatesKnownCodeBeforeReuse) {
  if (!ReadOnlyTestImage()) GTEST_SKIP() << "Requires a read-only test mount, as in the product";
  using Trace = std::unique_ptr<void, decltype(&native_stack_trace_release)>;
  Trace warm(CaptureFromSameCaller(), native_stack_trace_release);
  ASSERT_NE(nullptr, warm);
  EXPECT_EXIT({
    const auto library = android::base::GetExecutableDirectory() + "/libunwindstack_local.so";
    void* image = dlopen(library.c_str(), RTLD_NOW | RTLD_LOCAL);
    if (!image || dlclose(image)) _exit(93);
    DenyOpeningFiles();
    Trace next(CaptureFromSameCaller(), native_stack_trace_release);
    if (!next) _exit(94);
    const auto info = native_stack_trace_info(next.get());
    // An unload makes the old module facts ineligible. Failure to obtain the
    // required fresh snapshot must remain an explicit maps error, not success.
    _exit(info.count == 0 && info.error == ERROR_MAPS_PARSE ? 0 : 95);
  }, testing::ExitedWithCode(0), "");
}

struct SignalCaptureState { void* trace = nullptr; uint64_t pc = 0; };
static thread_local SignalCaptureState* signal_capture_state;
static void CaptureAtControlledSignal(int, siginfo_t*, void* context) {
  const auto& state = *static_cast<ucontext_t*>(context);
#if defined(__x86_64__)
  signal_capture_state->pc = static_cast<uintptr_t>(state.uc_mcontext.gregs[REG_RIP]);
#else
  signal_capture_state->pc = static_cast<uintptr_t>(state.uc_mcontext.gregs[REG_EIP]);
#endif
  signal_capture_state->trace = native_stack_trace_capture();
}

TEST(NativeTraceTest, SignalFallbackPreservesOriginalPcOrExplicitPartialError) {
  using Trace = std::unique_ptr<void, decltype(&native_stack_trace_release)>;
  Trace warm(CaptureFromSameCaller(), native_stack_trace_release);
  SignalCaptureState captured;
  struct sigaction action{}, previous{};
  action.sa_sigaction = CaptureAtControlledSignal;
  action.sa_flags = SA_SIGINFO;
  sigemptyset(&action.sa_mask);
  ASSERT_EQ(0, sigaction(SIGUSR1, &action, &previous));
  signal_capture_state = &captured;
  // Deliberately raise at this known idle call site, never during allocation
  // or a held capture lock. NativeTrace is not an async-signal-safe API.
  const int sent = raise(SIGUSR1);
  const int restored = sigaction(SIGUSR1, &previous, nullptr);
  signal_capture_state = nullptr;
  Trace trace(captured.trace, native_stack_trace_release);
  ASSERT_EQ(0, sent);
  ASSERT_EQ(0, restored);
  ASSERT_NE(nullptr, trace);
  LocalMaps maps;
  ASSERT_TRUE(maps.Parse());
  const auto reference = Unwinder::BuildFrameFromPcOnly(captured.pc, Regs::CurrentArch(), &maps,
      nullptr, Memory::CreateProcessMemoryThreadCached(getpid()), false);
  const auto info = native_stack_trace_info(trace.get());
  bool found = false;
  for (size_t i = 0; i < info.count; ++i) {
    NativeStackTraceFrame frame{};
    ASSERT_TRUE(native_stack_trace_frame(trace.get(), i, &frame));
    found |= frame.pc == reference.pc;
  }
  EXPECT_TRUE(found || info.error != ERROR_NONE)
      << "A complete stack must preserve the original unwinder's PC projection; error="
      << info.error << " raw_pc=" << captured.pc << " projected_pc=" << reference.pc;
}
#endif

}  // namespace
}  // namespace unwindstack
