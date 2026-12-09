// Copyright (C) 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

#include <statslog.h>

#include <android/util/ProtoOutputStream.h>

#include <algorithm>
#include <cstddef>
#include <cstdint>
#include <cstdlib>
#include <iterator>
#include <string>
#include <time.h>
#include <unistd.h>

namespace {

// These are the generated BinderLatencyProto field ids.  Keep the protobuf construction in
// ProtoOutputStream, as BinderLatencyObserver does, and delegate the final atom to generated
// libstatslog / libstatssocket rather than rebuilding the stats event transport here.
constexpr uint64_t kRepeatedApiStatsApiStats =
        1 | ::android::util::FIELD_TYPE_MESSAGE | ::android::util::FIELD_COUNT_REPEATED;
constexpr uint64_t kApiStatsDims =
        1 | ::android::util::FIELD_TYPE_MESSAGE | ::android::util::FIELD_COUNT_SINGLE;
constexpr uint64_t kApiStatsFirstBucketIndex =
        2 | ::android::util::FIELD_TYPE_INT32 | ::android::util::FIELD_COUNT_SINGLE;
constexpr uint64_t kApiStatsBuckets =
        3 | ::android::util::FIELD_TYPE_INT32 | ::android::util::FIELD_COUNT_REPEATED;
constexpr uint64_t kDimsProcessSource =
        1 | ::android::util::FIELD_TYPE_ENUM | ::android::util::FIELD_COUNT_SINGLE;
constexpr uint64_t kDimsServiceClassName =
        3 | ::android::util::FIELD_TYPE_STRING | ::android::util::FIELD_COUNT_SINGLE;
constexpr uint64_t kDimsServiceMethodName =
        5 | ::android::util::FIELD_TYPE_STRING | ::android::util::FIELD_COUNT_SINGLE;

constexpr size_t kMaxAtomSizeBytes = 4064;
constexpr size_t kLastHistogramBufferSizeBytes = 1000;
constexpr int kSystemServerProcessSource = 1;

struct NativeBinderCallsStatsLatencyHistogram {
    const uint8_t* binder_class;
    size_t binder_class_length;
    const uint8_t* method_name;
    size_t method_name_length;
    const int32_t* buckets;
    size_t bucket_count;
};

bool IsReadable(const void* pointer, size_t size) {
    return size == 0 || pointer != nullptr;
}

void WriteAtom(::android::util::ProtoOutputStream* proto, float sampling_interval,
               int32_t sharding_modulo, int32_t bucket_count, int32_t first_bucket_size,
               float bucket_scale_factor) {
    std::string bytes;
    if (!proto->serializeToString(&bytes)) {
        return;
    }
    const ::android::util::BytesField repeated_api_stats(bytes.data(), bytes.size());
    (void)::android::util::stats_write(::android::util::BINDER_LATENCY_REPORTED,
                                       repeated_api_stats, sampling_interval, sharding_modulo,
                                       bucket_count, first_bucket_size, bucket_scale_factor);
}

void AppendHistogram(::android::util::ProtoOutputStream* proto,
                     const NativeBinderCallsStatsLatencyHistogram& histogram) {
    const auto first = std::find_if(histogram.buckets,
                                    histogram.buckets + histogram.bucket_count,
                                    [](int32_t bucket) { return bucket != 0; });
    const size_t first_non_empty =
            first == histogram.buckets + histogram.bucket_count
                    ? 0
                    : static_cast<size_t>(first - histogram.buckets);
    const auto reverse = std::find_if(std::make_reverse_iterator(histogram.buckets + histogram.bucket_count),
                                      std::make_reverse_iterator(histogram.buckets),
                                      [](int32_t bucket) { return bucket != 0; });
    const size_t last_non_empty =
            reverse == std::make_reverse_iterator(histogram.buckets)
                    ? histogram.bucket_count - 1
                    : static_cast<size_t>(reverse.base() - histogram.buckets - 1);

    const uint64_t api_stats = proto->start(kRepeatedApiStatsApiStats);
    const uint64_t dims = proto->start(kApiStatsDims);
    proto->write(kDimsProcessSource, kSystemServerProcessSource);
    proto->write(kDimsServiceClassName,
                 reinterpret_cast<const char*>(histogram.binder_class),
                 histogram.binder_class_length);
    proto->write(kDimsServiceMethodName,
                 reinterpret_cast<const char*>(histogram.method_name),
                 histogram.method_name_length);
    proto->end(dims);
    proto->write(kApiStatsFirstBucketIndex, static_cast<int32_t>(first_non_empty));
    for (size_t bucket = first_non_empty; bucket <= last_non_empty; ++bucket) {
        proto->write(kApiStatsBuckets, histogram.buckets[bucket]);
    }
    proto->end(api_stats);
}

}  // namespace

extern "C" void native_binder_calls_stats_write_latency(
        const NativeBinderCallsStatsLatencyHistogram* histograms, size_t histogram_count,
        float sampling_interval, int32_t sharding_modulo, int32_t bucket_count,
        int32_t first_bucket_size, float bucket_scale_factor) {
    if (!IsReadable(histograms, histogram_count) || bucket_count <= 0 ||
        first_bucket_size <= 0 || bucket_scale_factor <= 0.0f || sampling_interval <= 0.0f ||
        sharding_modulo <= 0) {
        return;
    }

    ::android::util::ProtoOutputStream proto;
    size_t histograms_written = 0;
    for (size_t index = 0; index < histogram_count; ++index) {
        const auto& histogram = histograms[index];
        if (!IsReadable(histogram.binder_class, histogram.binder_class_length) ||
            !IsReadable(histogram.method_name, histogram.method_name_length) ||
            histogram.buckets == nullptr || histogram.bucket_count != static_cast<size_t>(bucket_count)) {
            continue;
        }
        // This is BinderLatencyObserver's conservative atom split, intentionally based on the
        // raw ProtoOutputStream size before adding the next histogram.
        if (proto.bytesWritten() + kLastHistogramBufferSizeBytes > kMaxAtomSizeBytes) {
            if (histograms_written != 0) {
                WriteAtom(&proto, sampling_interval, sharding_modulo, bucket_count,
                          first_bucket_size, bucket_scale_factor);
            }
            // ProtoOutputStream is deliberately non-copyable. Its established clear() path
            // starts the next atom without introducing a second encoder or socket writer.
            proto.clear();
            histograms_written = 0;
        }
        AppendHistogram(&proto, histogram);
        ++histograms_written;
    }
    if (histograms_written != 0) {
        WriteAtom(&proto, sampling_interval, sharding_modulo, bucket_count, first_bucket_size,
                  bucket_scale_factor);
    }
}

extern "C" int64_t native_binder_calls_stats_thread_cpu_micros() {
    timespec time = {};
    if (clock_gettime(CLOCK_THREAD_CPUTIME_ID, &time) != 0) {
        return 0;
    }
    return static_cast<int64_t>(time.tv_sec) * 1000000 + time.tv_nsec / 1000;
}

extern "C" int64_t native_binder_calls_stats_elapsed_realtime_micros() {
    timespec time = {};
    if (clock_gettime(CLOCK_BOOTTIME, &time) != 0) {
        return 0;
    }
    return static_cast<int64_t>(time.tv_sec) * 1000000 + time.tv_nsec / 1000;
}

extern "C" int32_t native_binder_calls_stats_current_tid() {
    return static_cast<int32_t>(gettid());
}

extern "C" uint32_t native_binder_calls_stats_random_bounded(uint32_t bound) {
    return bound == 0 ? 0 : arc4random_uniform(bound);
}
