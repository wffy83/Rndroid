/* Copyright (C) 2006 The Android Open Source Project
 * SPDX-License-Identifier: Apache-2.0
 */
#define LOG_TAG "Process"
#include "android_util_Process_proc.h"
#include <log/log.h>
#include <dirent.h>
#include <fcntl.h>
#include <limits.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/errno.h>
#include <unistd.h>
#include <android-base/unique_fd.h>
#include <algorithm>
#include <limits>
#include <memory>
#include <new>

namespace android {
bool processGetPidsForCommands(const ProcessProcStrings& commands, Vector<int32_t>& pids) {
    DIR *proc = opendir("/proc");
    if (proc == NULL) {
        fprintf(stderr, "/proc: %s\n", strerror(errno));
        return false;
    }

    struct dirent *d;
    while ((d = readdir(proc))) {
        int pid = atoi(d->d_name);
        if (pid <= 0) continue;

        char path[PATH_MAX];
        char data[PATH_MAX];
        snprintf(path, sizeof(path), "/proc/%d/cmdline", pid);

        int fd = open(path, O_RDONLY | O_CLOEXEC);
        if (fd < 0) {
            continue;
        }
        const int len = read(fd, data, sizeof(data)-1);
        close(fd);

        if (len < 0) {
            continue;
        }
        data[len] = 0;

        for (int i=0; i<len; i++) {
            if (data[i] == ' ') {
                data[i] = 0;
                break;
            }
        }

        for (size_t i=0; i<commands.size; i++) {
            if (strcmp(commands.at(commands.context, i), data) == 0) {
                pids.add(pid);
                break;
            }
        }
    }

    closedir(proc);

    return true;
}

void processReadProcLines(const char* file, const ProcessProcStrings& fields, int64_t* outputs) {
    const int count = static_cast<int>(fields.size);
    int i;
    int fd = open(file, O_RDONLY | O_CLOEXEC);

    if (fd >= 0) {
        //ALOGI("Clearing %" PRId32 " sizes", count);
        for (i=0; i<count; i++) {
            outputs[i] = 0;
        }

        const size_t BUFFER_SIZE = 4096;
        // Fixed original 4096-byte scratch buffer; no heap ownership or unchecked malloc.
        char buffer[BUFFER_SIZE];
        int len = read(fd, buffer, BUFFER_SIZE-1);
        close(fd);

        if (len < 0) {
            ALOGW("Unable to read %s", file);
            len = 0;
        }
        buffer[len] = 0;

        int foundCount = 0;

        char* p = buffer;
        while (*p && foundCount < count) {
            bool skipToEol = true;
            //ALOGI("Parsing at: %s", p);
            for (i=0; i<count; i++) {
                const char* field = fields.at(fields.context, static_cast<size_t>(i));
                const size_t fieldLength = strlen(field);
                if (strncmp(p, field, fieldLength) == 0) {
                    p += fieldLength;
                    while (*p == ' ' || *p == '\t') p++;
                    char* num = p;
                    while (*p >= '0' && *p <= '9') p++;
                    skipToEol = *p != '\n';
                    if (*p != 0) {
                        *p = 0;
                        p++;
                    }
                    char* end;
                    outputs[i] = strtoll(num, &end, 10);
                    //ALOGI("Field %s = %" PRId64, field, outputs[i]);
                    foundCount++;
                    break;
                }
            }
            if (skipToEol) {
                while (*p && *p != '\n') {
                    p++;
                }
                if (*p == '\n') {
                    p++;
                }
            }
        }

    } else {
        ALOGW("Unable to open %s", file);
    }

}
// Extracted unchanged field algorithm from android_os_Process_parseProcLineArray.
enum {
    PROC_TERM_MASK = 0xff,
    PROC_ZERO_TERM = 0,
    PROC_SPACE_TERM = ' ',
    PROC_COMBINE = 0x100,
    PROC_PARENS = 0x200,
    PROC_QUOTES = 0x400,
    PROC_CHAR = 0x800,
    PROC_OUT_STRING = 0x1000,
    PROC_OUT_LONG = 0x2000,
    PROC_OUT_FLOAT = 0x4000,
};
static constexpr bool kDebugProc = false;
static constexpr ssize_t kProcReadStackBufferSize = 1024;
static constexpr ssize_t kProcReadMinHeapBufferSize = 4096;

bool processParseProcLine(char* buffer, int32_t startIndex, int32_t endIndex,
        const int32_t* formatData, int32_t NF, const ProcessProcOutputs& outputs) {
    const int32_t NS = outputs.stringsCount;
    const int32_t NL = outputs.longsCount;
    const int32_t NR = outputs.floatsCount;
    int32_t i = startIndex;
    int32_t di = 0;

    bool res = true;

    for (int32_t fi=0; fi<NF; fi++) {
        // An unterminated paren/quoted field can exhaust the input. Check before
        // PROC_QUOTES reads its opening byte, retaining all prior output slots.
        if (i >= endIndex) { res = false; break; }
        int32_t mode = formatData[fi];
        if ((mode&PROC_PARENS) != 0) {
            i++;
        } else if ((mode&PROC_QUOTES) != 0) {
            if (buffer[i] == '"') {
                i++;
            } else {
                mode &= ~PROC_QUOTES;
            }
        }
        const char term = (char)(mode&PROC_TERM_MASK);
        const int32_t start = i;
        if (i >= endIndex) {
            if (kDebugProc) {
                ALOGW("Ran off end of data @%d", i);
            }
            res = false;
            break;
        }

        int32_t end = -1;
        if ((mode&PROC_PARENS) != 0) {
            while (i < endIndex && buffer[i] != ')') {
                i++;
            }
            end = i;
            if (i < endIndex) i++;
        } else if ((mode&PROC_QUOTES) != 0) {
            while (i < endIndex && buffer[i] != '"') {
                i++;
            }
            end = i;
            if (i < endIndex) i++;
        }
        while (i < endIndex && buffer[i] != term) {
            i++;
        }
        if (end < 0) {
            end = i;
        }

        if (i < endIndex) {
            i++;
            if ((mode&PROC_COMBINE) != 0) {
                while (i < endIndex && buffer[i] == term) {
                    i++;
                }
            }
        }

        //ALOGI("Field %" PRId32 ": %" PRId32 "-%" PRId32 " dest=%" PRId32 " mode=0x%" PRIx32 "\n", i, start, end, di, mode);

        if ((mode&(PROC_OUT_FLOAT|PROC_OUT_LONG|PROC_OUT_STRING)) != 0) {
            char c = buffer[end];
            buffer[end] = 0;
            if ((mode&PROC_OUT_FLOAT) != 0 && di < NR) {
                char* end;
                outputs.setFloat(outputs.context, di, strtof(buffer+start, &end));
            }
            if ((mode&PROC_OUT_LONG) != 0 && di < NL) {
                if ((mode&PROC_CHAR) != 0) {
                    // Caller wants single first character returned as one long.
                    outputs.setLong(outputs.context, di, buffer[start]);
                } else {
                    char* end;
                    outputs.setLong(outputs.context, di, strtoll(buffer+start, &end, 10));
                }
            }
            if ((mode&PROC_OUT_STRING) != 0 && di < NS) {
                outputs.setString(outputs.context, di, buffer+start);
            }
            buffer[end] = c;
            di++;
        }
    }

    return res;
}

int processReadProcFileFd(int fd, void* context,
        bool (*parse)(void*, char*, int32_t)) {
    // Most proc files we read are small, so we only go through the
    // loop once and use the stack buffer.  We allocate a buffer big
    // enough for the whole file.

    char readBufferStack[kProcReadStackBufferSize];
    std::unique_ptr<char[]> readBufferHeap;
    char* readBuffer = &readBufferStack[0];
    ssize_t readBufferSize = kProcReadStackBufferSize;
    ssize_t numberBytesRead;
    for (;;) {
        // By using pread, we can avoid an lseek to rewind the FD
        // before retry, saving a system call.
        numberBytesRead = pread(fd, readBuffer, readBufferSize, 0);
        if (numberBytesRead < 0 && errno == EINTR) {
            continue;
        }
        if (numberBytesRead < 0) {
            if (kDebugProc) {
                ALOGW("Unable to open process file: %s fd=%d\n", "<proc fd>", fd);
            }
            return 0;
        }
        if (numberBytesRead < readBufferSize) {
            break;
        }
        if (readBufferSize > std::numeric_limits<ssize_t>::max() / 2) {
            if (kDebugProc) {
                ALOGW("Proc file too big: %s fd=%d\n", "<proc fd>", fd);
            }
            return 0;
        }
        readBufferSize = std::max(readBufferSize * 2,
                                  kProcReadMinHeapBufferSize);
        readBufferHeap.reset();  // Free address space before getting more.
        readBufferHeap.reset(new (std::nothrow) char[readBufferSize]);
        if (!readBufferHeap) {
            return -ENOMEM;
        }
        readBuffer = readBufferHeap.get();
    }

    // pread finished with numberBytesRead < capacity; initialize the reserved
    // byte that the original parser saves/restores for an unterminated last field.
    readBuffer[numberBytesRead] = 0;
    // The parser may temporarily terminate fields in this same original buffer.
    return parse(context, readBuffer, static_cast<int32_t>(numberBytesRead)) ? 1 : 0;
}
} // namespace android

// Original Process native language boundary. No JNI/VM, owner registry or cached data.
// ABI-INTEROP: android_os_Process_getPidsForCommands
extern "C" void native_process_get_pids_for_commands_impl(const void* names, size_t count,
        const char* (*at)(const void*, size_t), void* result,
        void (*receive)(void*, bool, const int32_t*, size_t)) {
    android::Vector<int32_t> pids;
    const bool present = android::processGetPidsForCommands({names, count, at}, pids);
    receive(result, present, pids.array(), pids.size());
}

// ABI-INTEROP: android_os_Process_readProcLines
extern "C" void native_process_read_proc_lines_impl(const char* file, const void* names,
        size_t count, const char* (*at)(const void*, size_t), int64_t* outputs) {
    android::processReadProcLines(file, {names, count, at}, outputs);
}

// ABI-INTEROP: android_os_Process_readProcFile
extern "C" int native_process_read_proc_file_impl(const char* file,
        const int32_t* format, int32_t count, const android::ProcessProcOutputs* outputs) {
    android::base::unique_fd fd(open(file, O_RDONLY | O_CLOEXEC));
    if (!fd.ok()) return 0;
    struct ParseContext {
        const int32_t* format;
        int32_t count;
        const android::ProcessProcOutputs* outputs;
    } parser{format, count, outputs};
    return android::processReadProcFileFd(fd.get(), &parser,
            [](void* context, char* buffer, int32_t length) {
                auto* parser = static_cast<ParseContext*>(context);
                return android::processParseProcLine(buffer, 0, length,
                        parser->format, parser->count, *parser->outputs);
            });
}

// ABI-INTEROP: android_os_Process_parseProcLine
extern "C" bool native_process_parse_proc_line_impl(uint8_t* bytes, int32_t start, int32_t end,
        const int32_t* format, int32_t count, const android::ProcessProcOutputs* outputs) {
    return android::processParseProcLine(reinterpret_cast<char*>(bytes), start, end,
            format, count, *outputs);
}

// ABI-INTEROP: android_os_Process_getPids
extern "C" int native_process_get_pids_impl(const char* file, void* context,
        bool (*append)(void*, int32_t)) {
    DIR* directory = opendir(file);
    if (!directory) return 0;
    dirent* entry;
    while ((entry = readdir(directory)) != nullptr) {
        const char* p = entry->d_name;
        while (*p >= '0' && *p <= '9') ++p;
        if (*p != 0) continue;
        char* end;
        const int32_t pid = strtol(entry->d_name, &end, 10);
        if (!append(context, pid)) { closedir(directory); return -ENOMEM; }
    }
    closedir(directory);
    return 1;
}
