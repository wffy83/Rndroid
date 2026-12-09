// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Replaces IcingSearchEngineImpl's original JNI language call sites only.
// The original libicing owns the engine, filesystem, index and ICU4C segmenter.
#include "icing/icing-search-engine.h"
#include "icing/util/logging.h"
#include <google/protobuf/message_lite.h>
#include <cstdlib>
#include <limits>
#include <string_view>
#include <utility>
#if defined(__ANDROID__)
#include <sys/system_properties.h>
#endif

namespace {
using icing::lib::IcingSearchEngine;
struct Bytes { uint8_t* data; size_t length; bool out_of_memory; };
Bytes Serialize(const google::protobuf::MessageLite& proto) {
  const size_t length = proto.ByteSizeLong();
  // A nonnull allocation also represents a successful zero-length byte array.
  auto* data = static_cast<uint8_t*>(std::malloc(length == 0 ? 1 : length));
  if (data == nullptr) {
    ICING_LOG(icing::lib::ERROR) << "Failed to allocated bytes for jni protobuf";
    return {nullptr, 0, true};
  }
  proto.SerializeWithCachedSizesToArray(data);
  return {data, length, false};
}
bool Parse(const uint8_t* data, size_t length,
           google::protobuf::MessageLite* proto, const char* message) {
  // Original ParseFromArray takes the Java byte[]'s signed int length.
  if (length > static_cast<size_t>(std::numeric_limits<int>::max()) ||
      !proto->ParseFromArray(data, static_cast<int>(length))) {
    ICING_LOG(icing::lib::ERROR) << message;
    return false;
  }
  return true;
}
std::string_view Text(const uint8_t* data, size_t length) {
  return {reinterpret_cast<const char*>(data), length};
}
// Diagnostic-only read of the existing boot flags; no new library dependency,
// logging-level mutation or engine/configuration state is introduced.
bool AppSearchDiagnosticEnabled() {
#if defined(__ANDROID__)
  const auto enabled = [](const char* name) {
    char value[PROP_VALUE_MAX] = {};
    __system_property_get(name, value);
    const std::string_view text(value);
    return text == "1" || text == "true" || text == "y" || text == "yes" || text == "on";
  };
  return enabled("ro.boot.native_core_diagnostic") ||
         enabled("ro.boot.native_core_diagnostic_ams_ready");
#else
  return false;
#endif
}
}  // namespace

extern "C" {
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeCreate(byte[])
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeCreate
__attribute__((visibility("default"))) void* native_icing_engine_create(
    const uint8_t* data, size_t length) {
  icing::lib::IcingSearchEngineOptions options;
  if (!Parse(data, length, &options,
             "Failed to parse IcingSearchEngineOptions in nativeCreate")) return nullptr;
  // This product already excludes reverse_jni and uses ICU4C. The original
  // optional JniCache is null; no substitute cache or Java forwarding exists.
  return new IcingSearchEngine(options);
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeDestroy(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeDestroy
__attribute__((visibility("default"))) void native_icing_engine_destroy(void* engine) {
  delete static_cast<IcingSearchEngine*>(engine);
}
// Rust owns this output allocation until decode/logging has completely returned.
// Original JNI: IcingSearchEngineImpl native result byte[] release, not an Android API.
// ABI-INTEROP: SerializeProtoToJniByteArray, free
__attribute__((visibility("default"))) void native_icing_result_release(uint8_t* data) {
  std::free(data);
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeInitialize(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeInitialize
__attribute__((visibility("default"))) Bytes native_icing_initialize(void* engine) {
  const bool diagnostic = AppSearchDiagnosticEnabled();
  if (diagnostic) {
    ICING_LOG(icing::lib::INFO) << "NativeAppSearchDiag phase=icing.initialize.enter";
  }
  auto result = static_cast<IcingSearchEngine*>(engine)->Initialize();
  if (diagnostic) {
    const auto& stats = result.initialize_stats();
    ICING_LOG(icing::lib::INFO) << "NativeAppSearchDiag phase=icing.initialize.return status_present="
        << result.has_status() << " status=" << static_cast<int>(result.status().code())
        << " stats_present=" << result.has_initialize_stats()
        << " document_recovery=" << static_cast<int>(stats.document_store_recovery_cause())
        << " schema_recovery=" << static_cast<int>(stats.schema_store_recovery_cause())
        << " term_recovery=" << static_cast<int>(stats.index_restoration_cause())
        << " integer_recovery=" << static_cast<int>(stats.integer_index_restoration_cause())
        << " join_recovery=" << static_cast<int>(stats.qualified_id_join_index_restoration_cause());
  }
  return Serialize(result);
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeGetSchema(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeGetSchema
__attribute__((visibility("default"))) Bytes native_icing_get_schema(void* engine) {
  return Serialize(static_cast<IcingSearchEngine*>(engine)->GetSchema());
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeGetAllNamespaces(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeGetAllNamespaces
__attribute__((visibility("default"))) Bytes native_icing_get_all_namespaces(void* engine) {
  return Serialize(static_cast<IcingSearchEngine*>(engine)->GetAllNamespaces());
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeGetStorageInfo(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeGetStorageInfo
__attribute__((visibility("default"))) Bytes native_icing_get_storage_info(void* engine) {
  return Serialize(static_cast<IcingSearchEngine*>(engine)->GetStorageInfo());
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeSetSchema(Object,byte[],boolean)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeSetSchema
__attribute__((visibility("default"))) Bytes native_icing_set_schema(
    void* engine, const uint8_t* data, size_t length, bool force_override) {
  icing::lib::SchemaProto schema;
  if (!Parse(data, length, &schema, "Failed to parse SchemaProto in nativeSetSchema"))
    return {nullptr, 0, false};
  auto result = static_cast<IcingSearchEngine*>(engine)->SetSchema(
      std::move(schema), force_override);
  if (AppSearchDiagnosticEnabled()) {
    ICING_LOG(icing::lib::INFO) << "NativeAppSearchDiag phase=icing.schema.return status_present="
        << result.has_status() << " status=" << static_cast<int>(result.status().code());
  }
  return Serialize(result);
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativePut(Object,byte[])
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativePut
__attribute__((visibility("default"))) Bytes native_icing_put(
    void* engine, const uint8_t* data, size_t length) {
  icing::lib::DocumentProto document;
  if (!Parse(data, length, &document, "Failed to parse DocumentProto in nativePut"))
    return {nullptr, 0, false};
  auto result = static_cast<IcingSearchEngine*>(engine)->Put(std::move(document));
  if (AppSearchDiagnosticEnabled()) {
    ICING_LOG(icing::lib::INFO) << "NativeAppSearchDiag phase=icing.put.return status_present="
        << result.has_status() << " status=" << static_cast<int>(result.status().code());
  }
  return Serialize(result);
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativePersistToDisk(Object,int)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativePersistToDisk
__attribute__((visibility("default"))) Bytes native_icing_persist(void* engine, int32_t type) {
  if (!icing::lib::PersistType::Code_IsValid(type)) {
    ICING_LOG(icing::lib::ERROR) << "Invalid persist type in nativePersistToDisk";
    return {nullptr, 0, false};
  }
  auto result = static_cast<IcingSearchEngine*>(engine)->PersistToDisk(
      static_cast<icing::lib::PersistType::Code>(type));
  if (AppSearchDiagnosticEnabled()) {
    ICING_LOG(icing::lib::INFO) << "NativeAppSearchDiag phase=icing.persist.return type=" << type
        << " status_present=" << result.has_status()
        << " status=" << static_cast<int>(result.status().code());
  }
  return Serialize(result);
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeReset(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeReset
__attribute__((visibility("default"))) Bytes native_icing_reset(void* engine) {
  return Serialize(static_cast<IcingSearchEngine*>(engine)->Reset());
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeGetOptimizeInfo(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeGetOptimizeInfo
__attribute__((visibility("default"))) Bytes native_icing_get_optimize_info(void* engine) {
  return Serialize(static_cast<IcingSearchEngine*>(engine)->GetOptimizeInfo());
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeOptimize(Object)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeOptimize
__attribute__((visibility("default"))) Bytes native_icing_optimize(void* engine) {
  return Serialize(static_cast<IcingSearchEngine*>(engine)->Optimize());
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeGet(Object,String,String,byte[])
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeGet
__attribute__((visibility("default"))) Bytes native_icing_get(void* engine,
    const uint8_t* ns, size_t ns_length, const uint8_t* uri, size_t uri_length,
    const uint8_t* data, size_t length) {
  icing::lib::GetResultSpecProto spec;
  if (!Parse(data, length, &spec, "Failed to parse GetResultSpecProto in nativeGet"))
    return {nullptr, 0, false};
  return Serialize(static_cast<IcingSearchEngine*>(engine)->Get(
      Text(ns, ns_length), Text(uri, uri_length), spec));
}
// Original JNI: com.google.android.icing.IcingSearchEngineImpl#nativeDelete(Object,String,String)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeDelete
__attribute__((visibility("default"))) Bytes native_icing_delete(void* engine,
    const uint8_t* ns, size_t ns_length, const uint8_t* uri, size_t uri_length) {
  return Serialize(static_cast<IcingSearchEngine*>(engine)->Delete(Text(ns, ns_length), Text(uri, uri_length)));
}
// Original JNI: IcingSearchEngineImpl#nativeDeleteByQuery(Object,byte[],boolean)
// ABI-INTEROP: Java_com_google_android_icing_IcingSearchEngineImpl_nativeDeleteByQuery
__attribute__((visibility("default"))) Bytes native_icing_delete_by_query(
    void* engine, const uint8_t* data, size_t length, bool return_deleted_document_info) {
  icing::lib::SearchSpecProto spec;
  // Preserve the original JNI diagnostic, including its nativeSearch spelling.
  if (!Parse(data, length, &spec, "Failed to parse SearchSpecProto in nativeSearch"))
    return {nullptr, 0, false};
  return Serialize(static_cast<IcingSearchEngine*>(engine)->DeleteByQuery(
      spec, return_deleted_document_info));
}
}  // extern "C"
