// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#define LOG_TAG "ActivityManager"

#include <android-base/properties.h>
#include <debuggerd/client.h>
#include <dump_type.h>
#include <errno.h>
#include <fcntl.h>
#include <log/log.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <sys/mman.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>
#include <utils/SystemClock.h>

#include <algorithm>
#include <mutex>
#include <string>
#include <utility>
#include <vector>

#include <dirent.h>

namespace {

constexpr char kAnrTraceDirectory[] = "/data/anr";
constexpr char kAnrTracePrefix[] = "anr_";
constexpr int64_t kDayInMilliseconds = 24LL * 60 * 60 * 1000;
constexpr int kNativeDumpTimeoutSeconds = 2;
using FormatDate = bool (*)(void*, int64_t, char*, size_t);

std::recursive_mutex gCreateMutex;

void SetOutput(char* output, size_t capacity, const std::string& value) {
    if (output == nullptr || capacity == 0) return;
    snprintf(output, capacity, "%s", value.c_str());
}

std::string ErrnoMessage(const char* operation) {
    const int saved_errno = errno;
    char buffer[256];
    snprintf(buffer, sizeof(buffer), "%s: %s", operation, strerror(saved_errno));
    return buffer;
}

bool WriteAll(int fd, const std::string& value) {
    const char* cursor = value.data();
    size_t remaining = value.size();
    while (remaining != 0) {
        ssize_t count;
        do {
            count = write(fd, cursor, remaining);
        } while (count < 0 && errno == EINTR);
        if (count <= 0) return false;
        cursor += count;
        remaining -= static_cast<size_t>(count);
    }
    return true;
}

// Debug.dumpTraces' native backend and its original flushing postfix. The caller
// still owns fd; debuggerd borrows it and closes only its dup. A flush failure logs
// after the dump and does not replace its result or discard a partial trace.
int DumpNativeTracesToFile(int32_t pid, int timeout_seconds, int fd) {
    const int result = dump_backtrace_to_file_timeout(
            pid, kDebuggerdNativeBacktrace, timeout_seconds, fd);
    if (fdatasync(fd) != 0) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_ERROR, LOG_TAG,
                "Failed flushing trace.: %s", strerror(errno));
    }
    return result;
}

int64_t RealtimeMilliseconds() {
    timespec now = {};
    if (clock_gettime(CLOCK_REALTIME, &now) != 0) return 0;
    return static_cast<int64_t>(now.tv_sec) * 1000 + now.tv_nsec / 1000000;
}

struct TraceEntry {
    std::string path;
    int64_t modified_milliseconds;
    bool directory;
};

void MaybePruneOldTraces() {
    DIR* directory = opendir(kAnrTraceDirectory);
    if (directory == nullptr) return;

    std::vector<TraceEntry> entries;
    int readdir_error = 0;
    while (true) {
        errno = 0;
        dirent* entry = readdir(directory);
        if (entry == nullptr) {
            readdir_error = errno;
            break;
        }
        if (strcmp(entry->d_name, ".") == 0 || strcmp(entry->d_name, "..") == 0) continue;
        std::string path = std::string(kAnrTraceDirectory) + "/" + entry->d_name;
        struct stat status = {};
        int64_t modified_milliseconds = 0;
        bool is_directory = false;
        if (stat(path.c_str(), &status) == 0) {
            modified_milliseconds = static_cast<int64_t>(status.st_mtim.tv_sec) * 1000 +
                    status.st_mtim.tv_nsec / 1000000;
            is_directory = S_ISDIR(status.st_mode);
        }
        entries.push_back({std::move(path), modified_milliseconds, is_directory});
    }
    if (readdir_error != 0) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG, "Unable to enumerate all ANR traces: %s", strerror(readdir_error));
    }
    closedir(directory);

    std::stable_sort(entries.begin(), entries.end(), [](const TraceEntry& left,
                                                         const TraceEntry& right) {
        return left.modified_milliseconds > right.modified_milliseconds;
    });
    const int max_count = android::base::GetIntProperty("tombstoned.max_anr_count", 64);
    const int64_t now_milliseconds = RealtimeMilliseconds();
    for (size_t index = 0; index < entries.size(); ++index) {
        const TraceEntry& entry = entries[index];
        const bool beyond_count = static_cast<int64_t>(index) > max_count;
        const bool expired = now_milliseconds - entry.modified_milliseconds > kDayInMilliseconds;
        if (!beyond_count && !expired) continue;
        const int result = entry.directory ? rmdir(entry.path.c_str()) : unlink(entry.path.c_str());
        if (result != 0) {
            __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG, "Unable to prune stale trace file %s: %s", entry.path.c_str(), strerror(errno));
        }
    }
}

bool CreateTraceFile(std::string* path, int* fd, std::string* error,
                     void* format_context, FormatDate format_date, bool* format_failure) {
    timespec now = {};
    if (clock_gettime(CLOCK_REALTIME, &now) != 0) {
        *error = ErrnoMessage("clock_gettime(CLOCK_REALTIME) failed");
        return false;
    }
    char date[128] = {};
    const int64_t millis = static_cast<int64_t>(now.tv_sec) * 1000 +
            now.tv_nsec / 1000000;
    if (format_date == nullptr || !format_date(format_context, millis, date, sizeof(date))) {
        *format_failure = true;
        *error = "SimpleDateFormat ANR trace timestamp failed";
        return false;
    }
    const std::string candidate = std::string(kAnrTraceDirectory) + "/" +
            kAnrTracePrefix + date;
    int opened;
    do {
        opened = open(candidate.c_str(), O_CREAT | O_EXCL | O_WRONLY | O_CLOEXEC, 0600);
    } while (opened < 0 && errno == EINTR);
    if (opened < 0) {
        *error = ErrnoMessage("unable to create ANR dump file");
        return false;
    }
    if (fchmod(opened, 0600) != 0) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG, "Unable to set ANR trace permissions on %s: %s", candidate.c_str(), strerror(errno));
    }
    *path = candidate;
    *fd = opened;
    return true;
}

}  // namespace

// Rust owns the original Future/File references. Each borrowed callback is synchronous;
// its context holds those roots and any escaping Throwable through this foreign RETURN.
using TempDumpPath = int (*)(void*, int64_t, char*, size_t);
using CollectPids = const int32_t* (*)(void*, int, size_t*);
using ReportIo = bool (*)(void*, const char*, const char*);
using CollectionProgress = const uint8_t* (*)(void*, int, int32_t, size_t*);

using HeaderReceiver = bool (*)(const void*, const uint8_t*, size_t);
using WriteHeaders = bool (*)(void*, const void*, HeaderReceiver);

// ABI-INTEROP: dump_backtrace_to_file_timeout
extern "C" int native_activity_manager_collect_anr_trace(
        const int32_t* first_pids, size_t first_count, void* headers, WriteHeaders write_headers,
        void* collection, TempDumpPath temp_path, CollectPids collect_pids, ReportIo report_io,
        CollectionProgress progress,
        int64_t* first_pid_end, char* path, size_t path_capacity, char* error, size_t error_capacity,
        void* format_context, FormatDate format_date) {
    if (path != nullptr && path_capacity != 0) path[0] = '\0';
    if (error != nullptr && error_capacity != 0) error[0] = '\0';
    *first_pid_end = -1;
    std::string trace_path;
    std::string create_error;
    int fd = -1;
    bool format_failure = false;
    {
        std::lock_guard<std::recursive_mutex> lock(gCreateMutex);
        if (!CreateTraceFile(&trace_path, &fd, &create_error,
                             format_context, format_date, &format_failure)) {
            SetOutput(error, error_capacity, create_error);
            return format_failure ? -2 : -1;
        }
    }
    // Own the same descriptor through all Future callbacks and their error readout. A
    // partially written trace is retained on timeout, I/O error or thrown callback.
    struct CloseTrace { int fd; ~CloseTrace() { close(fd); } } close_trace{fd};
    if (path == nullptr || trace_path.size() + 1 > path_capacity) {
        SetOutput(error, error_capacity, "ANR trace output buffer is too small");
        return -1;
    }
    SetOutput(path, path_capacity, trace_path);
    const auto append = [&](const std::string& text) {
        if (WriteAll(fd, text)) return true;
        const std::string detail = ErrnoMessage("append ANR trace");
        return report_io(collection, "Exception writing to ANR dump file:", detail.c_str());
    };
    // File creation and its descriptor already succeeded. Match the original
    // String.getBytes point; the borrowed bytes retire as this append returns.
    const auto receive_headers = [](const void* context, const uint8_t* bytes, size_t count) {
        const auto& writer = *static_cast<const decltype(append)*>(context);
        return writer(std::string(reinterpret_cast<const char*>(bytes), count));
    };
    if (write_headers != nullptr && !write_headers(headers, &append, receive_headers)) return -3;
    const auto notify = [&](int event, int32_t pid = 0) {
        // Ordinary WM/Watchdog helper calls have the original null latencyTracker.
        if (progress == nullptr) return true;
        size_t length = 0;
        const uint8_t* bytes = progress(collection, event, pid, &length);
        if (length == SIZE_MAX) return false;
        return length == 0 || append(std::string(reinterpret_cast<const char*>(bytes), length));
    };
    int64_t remaining = 20000LL * android::base::HwTimeoutMultiplier();
    bool expired = false;
    bool copied = false;
    // firstPidFilePromise == null skips this whole block, including its clocks.
    if (temp_path != nullptr && first_count != 0) {
        const int64_t start = android::elapsedRealtime();
        char temporary[512] = {};
        (void)notify(0);
        const int result = temp_path(collection, remaining, temporary, sizeof(temporary));
        if (result < 0) { (void)notify(1, 0); return -3; }
        if (result > 0) {
            int input;
            do { input = open(temporary, O_RDONLY | O_CLOEXEC); } while (input < 0 && errno == EINTR);
            std::string io_error;
            if (input < 0) { io_error = ErrnoMessage("open ANR temporary dump"); }
            else {
                char bytes[8192];
                while (io_error.empty()) {
                    ssize_t count;
                    do { count = read(input, bytes, sizeof(bytes)); } while (count < 0 && errno == EINTR);
                    if (count == 0) break;
                    if (count < 0) { io_error = ErrnoMessage("read ANR temporary dump"); break; }
                    if (!WriteAll(fd, std::string(bytes, static_cast<size_t>(count)))) {
                        io_error = ErrnoMessage("copy ANR temporary dump"); break;
                    }
                }
                if (close(input) != 0 && io_error.empty()) io_error = ErrnoMessage("close ANR temporary dump");
            }
            if (io_error.empty()) {
                copied = true;
                // Files.copy succeeds before the original File.delete. A failed delete is
                // only a warning; a failed copy leaves the temporary file intact.
                (void)unlink(temporary);
            } else if (!report_io(collection, "Failed to read the first pid's predump file", io_error.c_str())) {
                (void)notify(1, 0); return -3;
            }
        }
        (void)notify(1, copied ? 1 : 0);
        remaining -= android::elapsedRealtime() - start;
        if (remaining <= 0) {
            __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_ERROR, LOG_TAG, "Aborting stack trace dump (currently copying primary pid%d); deadline exceeded.", first_pids[0]);
            expired = true;
        } else if (copied && first_pids[0] != getpid()) {
            struct stat status = {};
            *first_pid_end = stat(trace_path.c_str(), &status) == 0 ? status.st_size : 0;
        }
        if (!expired && copied && !notify(10)) return -3;
    }
    const auto dump = [&](int32_t pid, const char* group, bool native_group, bool primary) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_INFO, LOG_TAG, "Collecting stacks for %s pid %d", group, pid);
        (void)notify(8, pid);
        const int64_t start = android::elapsedRealtime();
        if (!native_group && !append("----- dumping pid: " + std::to_string(pid) + " at " +
                std::to_string(android::uptimeMillis()) + "\n")) { (void)notify(9); return false; }
        const int64_t timeout = native_group ? std::min<int64_t>(remaining,
                1000LL * kNativeDumpTimeoutSeconds * android::base::HwTimeoutMultiplier()) : remaining;
        // Preserve Debug's original integer-seconds conversion, including <=0 semantics.
        if (DumpNativeTracesToFile(pid, static_cast<int>(timeout / 1000), fd) != 0) __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG, "Native stack dump failed for pid %d", pid);
        // The original helper returns timeTaken before its latency finally runs.
        const int64_t time_taken = android::elapsedRealtime() - start;
        (void)notify(9);
        remaining -= time_taken;
        if (remaining <= 0) {
            __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_ERROR, LOG_TAG, "Aborting stack trace dump (current %s pid=%d); deadline exceeded.", group, pid);
            expired = true;
        } else if (primary && pid != getpid()) {
            struct stat status = {};
            *first_pid_end = stat(trace_path.c_str(), &status) == 0 ? status.st_size : 0;
            if (!notify(10)) return false;
        }
        return true;
    };
    if (!expired) (void)notify(2);
    for (size_t i = copied ? 1 : 0; i < first_count && !expired; ++i) {
        if (!dump(first_pids[i], "first", false, i == 0)) return -3;
    }
    if (!expired) (void)notify(3);
    if (!expired) {
        size_t count = 0;
        const int32_t* pids = collect_pids(collection, 0, &count);
        if (count == SIZE_MAX) return -3;
        if (pids != nullptr) (void)notify(4);
        for (size_t i = 0; i < count && !expired; ++i) {
            if (!dump(pids[i], "native", true, false)) return -3;
        }
        if (!expired && pids != nullptr) (void)notify(5);
    }
    if (!expired) {
        size_t count = 0;
        const int32_t* pids = collect_pids(collection, 1, &count);
        if (count == SIZE_MAX) return -3;
        if (pids != nullptr) (void)notify(6);
        for (size_t i = 0; i < count && !expired; ++i) {
            if (!dump(pids[i], "extra", false, false)) return -3;
        }
        if (!expired && pids != nullptr) (void)notify(7);
    }
    if (!expired && !append("----- dumping ended at " + std::to_string(android::uptimeMillis()) + "\n")) return -3;
    MaybePruneOldTraces();
    return 0;
}


// ABI-INTEROP: dump_backtrace_to_file_timeout
// StackTracesDumpHelper's temporary-file/native-primary language boundary. No Rust owner
// state, worker, interception table or debugger signal handler is created here.
extern "C" int native_activity_manager_predump_anr_trace(int32_t pid,
        char* path, size_t path_capacity, char* error, size_t error_capacity,
        const void* latency, void (*progress)(const void*, int, int32_t)) {
    if (path != nullptr && path_capacity != 0) path[0] = '\0';
    if (error != nullptr && error_capacity != 0) error[0] = '\0';
    char temporary[] = "/data/anr/temp_anr_XXXXXX.txt";
    int fd = mkostemps(temporary, 4, O_CLOEXEC);
    if (fd < 0) { SetOutput(error, error_capacity, ErrnoMessage("Exception creating temporary ANR dump file")); return -1; }
    if (path == nullptr || strlen(temporary) + 1 > path_capacity) {
        close(fd);
        SetOutput(error, error_capacity, "ANR temporary-file output buffer is too small");
        return -1;
    }
    progress(latency, 0, pid);
    const int64_t start = android::elapsedRealtime();
    const std::string header = "----- dumping pid: " + std::to_string(pid) + " at " +
            std::to_string(android::uptimeMillis()) + "\n";
    if (!WriteAll(fd, header)) __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG, "Unable to append ANR temporary-file header: %s", strerror(errno));
    const int timeout = 10 * android::base::HwTimeoutMultiplier();
    if (DumpNativeTracesToFile(pid, timeout, fd) != 0) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG, "Native primary stack predump failed for pid %d", pid);
    }
    const int64_t time_taken = android::elapsedRealtime() - start;
    progress(latency, 1, pid);
    if (time_taken >= 10000LL * android::base::HwTimeoutMultiplier()) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_ERROR, LOG_TAG, "Aborted stack trace dump (current primary pid=%d); deadline exceeded", pid);
        progress(latency, 2, pid);
    }
    close(fd);
    SetOutput(path, path_capacity, temporary);
    return 0;
}

// ABI-INTEROP: dump_backtrace_to_file_timeout
// ART's SIGQUIT logger is removed. This bounded, synchronous Native backend keeps
// the target alive, borrows one temporary memfd, and never publishes an ANR File.
extern "C" int native_activity_manager_dump_anr_to_log(int32_t pid, void* context,
        void (*line)(void*, const uint8_t*, size_t)) {
    const int fd = memfd_create("anr-log", MFD_CLOEXEC);
    if (fd < 0) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG,
                "Unable to create temporary Native ANR log buffer: %s", strerror(errno));
        return -1;
    }
    struct CloseLog { int fd; ~CloseLog() { close(fd); } } close_log{fd};
    const int result = dump_backtrace_to_file_timeout(pid, kDebuggerdNativeBacktrace,
            kNativeDumpTimeoutSeconds * android::base::HwTimeoutMultiplier(), fd);
    if (lseek(fd, 0, SEEK_SET) < 0) {
        __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG,
                "Unable to rewind Native ANR log buffer: %s", strerror(errno));
        return -1;
    }
    char bytes[8192];
    std::string pending;
    while (true) {
        ssize_t count;
        do { count = read(fd, bytes, sizeof(bytes)); } while (count < 0 && errno == EINTR);
        if (count <= 0) {
            if (count < 0) __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG,
                    "Unable to read Native ANR log buffer: %s", strerror(errno));
            break;
        }
        pending.append(bytes, static_cast<size_t>(count));
        size_t start = 0;
        size_t end;
        while ((end = pending.find('\n', start)) != std::string::npos) {
            line(context, reinterpret_cast<const uint8_t*>(pending.data() + start), end - start);
            start = end + 1;
        }
        pending.erase(0, start);
    }
    if (!pending.empty()) line(context, reinterpret_cast<const uint8_t*>(pending.data()), pending.size());
    if (result != 0) __android_log_buf_print(LOG_ID_SYSTEM, ANDROID_LOG_WARN, LOG_TAG,
            "Native ANR log dump failed for pid %d; any partial output is retained above", pid);
    return result;
}
