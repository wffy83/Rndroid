// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// android.util.EventLog's original JNI writeEvent overloads use this liblog
// event-list encoder through eventlog_helper.h; no Java/ART state is retained.
#include "eventlog_native.h"
#include <log/log_event_list.h>
#include <log/log_read.h>

#include <cerrno>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <memory>
#include <string>

namespace {
constexpr int32_t kNull = 0;
constexpr int32_t kInt32 = 1;
constexpr int32_t kInt64 = 2;
constexpr int32_t kFloat32 = 3;
constexpr int32_t kString = 4;
}  // namespace

// API: M:android.util.EventLog#writeEvent(int,int)
extern "C" int32_t native_event_log_write_int32(int32_t tag, int32_t value) {
    android_log_event_list context(tag);
    context << value;
    return context.write(LOG_ID_EVENTS);
}

// API: M:android.util.EventLog#writeEvent(int,long)
extern "C" int32_t native_event_log_write_int64(int32_t tag, int64_t value) {
    android_log_event_list context(tag);
    context << value;
    return context.write(LOG_ID_EVENTS);
}

// API: M:android.util.EventLog#writeEvent(int,java.lang.Object...)
extern "C" int32_t native_event_log_write_array(int32_t tag, size_t count, bool null_array,
        void* source, void (*next)(void*, size_t, NativeEventLogItem*)) {
    android_log_event_list context(tag);
    if (null_array) {
        context << "[NULL]";
        return context.write(LOG_ID_EVENTS);
    }
    if (count != 0 && next == nullptr) return -EINVAL;
    // eventlog_helper.h consumes at most 255 Java Object[] elements, then writes
    // the resulting list even when the encoder recorded an error partway through.
    for (size_t index = 0; index < count && index < 255; ++index) {
        if (context.status()) break;
        NativeEventLogItem item;
        next(source, index, &item);
        switch (item.kind) {
            case kNull:
                context << "NULL";
                break;
            case kInt32:
                context << static_cast<int32_t>(item.number);
                break;
            case kInt64:
                context << item.number;
                break;
            case kFloat32:
                context << item.fractional;
                break;
            case kString:
                if (item.text == nullptr) return -EINVAL;
                context << std::string(reinterpret_cast<const char*>(item.text),
                                       item.text_length);
                break;
            default:
                // Java throws IllegalArgumentException for an unsupported Object item.
                return -EINVAL;
        }
    }
    return context.write(LOG_ID_EVENTS);
}

// Original EventLogHelper::writeEventFloat / writeEventString, with no VM handles.
// API: M:android.util.EventLog#writeEvent(int,float)
extern "C" int32_t native_event_log_write_float32(int32_t tag, float value) {
    android_log_event_list context(tag);
    context << value;
    return context.write(LOG_ID_EVENTS);
}
// API: M:android.util.EventLog#writeEvent(int,String)
extern "C" int32_t native_event_log_write_string(int32_t tag, const uint8_t* bytes,
                                               size_t length, bool present) {
    android_log_event_list context(tag);
    if (present) {
        if (length != 0 && bytes == nullptr) return -EINVAL;
        context << std::string(length == 0 ? "" : reinterpret_cast<const char*>(bytes), length);
    } else {
        context << "NULL";
    }
    return context.write(LOG_ID_EVENTS);
}

// liblog exposes its logger-reader implementation only on Android. The existing
// Host stateless write peer stays unchanged; the stateful Rust owner is device-only.
#if defined(__ANDROID__)
// eventlog_helper.h::readEvents: same liblog logger list, filters, statuses and lifetime.
// The synchronous receiver replaces only NewByteArray/NewObject/Collection.add JNI calls.
// API: M:android.util.EventLog#readEvents(int[],java.util.Collection<android.util.EventLog.Event>), M:android.util.EventLog#readEventsOnWrapping(int[],long,java.util.Collection<android.util.EventLog.Event>)
extern "C" NativeEventLogReadResult native_event_log_read(const int32_t* tags, size_t count,
        int64_t timestamp, bool wrapping, void* context, NativeEventLogReceive receive) {
    const int mode = ANDROID_LOG_NONBLOCK | (wrapping ? ANDROID_LOG_WRAP : 0);
    std::unique_ptr<logger_list, decltype(&android_logger_list_close)> list(
            nullptr, android_logger_list_close);
    if (timestamp) {
        list.reset(android_logger_list_alloc_time(mode,
                log_time(timestamp / NS_PER_SEC, timestamp % NS_PER_SEC), 0));
    } else {
        list.reset(android_logger_list_alloc(mode, 0, 0));
    }
    if (!list) return {1, errno};
    if (!android_logger_open(list.get(), LOG_ID_EVENTS)) return {1, errno};
    for (;;) {
        log_msg message;
        const int result = android_logger_list_read(list.get(), &message);
        if (result == 0) return {0, 0};
        if (result < 0) {
            if (result == -EINTR) continue;
            if (result == -EINVAL) return {2, 0};
            return result == -EAGAIN ? NativeEventLogReadResult{0, 0}
                                     : NativeEventLogReadResult{1, -result};
        }
        if (message.id() != LOG_ID_EVENTS) continue;
        // liblog normally establishes this range. Keep a malformed native record an
        // explicit short-event failure rather than dereferencing a missing/unaligned tag.
        const char* payload = message.msg();
        if (payload == nullptr || message.entry.len < sizeof(int32_t) ||
            static_cast<size_t>(message.entry.hdr_size) + sizeof(int32_t) >
                    static_cast<size_t>(result)) return {2, 0};
        int32_t tag;
        std::memcpy(&tag, payload, sizeof(tag));
        bool found = false;
        for (size_t index = 0; !found && index < count; ++index) found = tag == tags[index];
        if (!found) continue;
        if (receive(context, message.buf, static_cast<size_t>(result)) != 0) return {3, 0};
    }
}

#endif  // __ANDROID__
