/*
 * Copyright (C) 2007 The Android Open Source Project
 *
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *
 *      http://www.apache.org/licenses/LICENSE-2.0
 *
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */
// Modified for the Native Android port.

#undef LOG_TAG
#define LOG_TAG "CursorWindow"
#define LOG_NDEBUG 0

#include <inttypes.h>
#if !defined(NATIVE_SQLITE_RUNTIME)
#include <jni.h>
#include <nativehelper/JNIHelp.h>
#include <android_runtime/AndroidRuntime.h>
#endif

#include <utils/Log.h>
#include <utils/String8.h>
#include <utils/String16.h>
#include <utils/Unicode.h>

#include <stdio.h>
#include <string.h>
#include <unistd.h>
#include <sys/types.h>
#include <dirent.h>

#undef LOG_NDEBUG
#define LOG_NDEBUG 1

#include <androidfw/CursorWindow.h>
#if defined(NATIVE_SQLITE_RUNTIME)
#include <android/binder_libbinder.h>
#include <binder/Parcel.h>
#include <memory>

// Existing original platform-string codec: no JNI objects or VM dependency.
extern "C" size_t native_platform_string_encoded_length(const uint16_t*, size_t);
extern "C" size_t native_platform_string_encode(const uint16_t*, size_t, char*);
#endif
#if !defined(NATIVE_SQLITE_RUNTIME)
#include "android_os_Parcel.h"
#include "android_util_Binder.h"
#include "android_database_SQLiteCommon.h"

#include "core_jni_helpers.h"
#endif

namespace android {

static int32_t getType(CursorWindow* window, int row, int column) {
    LOG_WINDOW("returning column type affinity for %d,%d from %p", row, column, window);
    CursorWindow::FieldSlot* slot = window->getFieldSlot(row, column);
    // Preserve the legacy invalid-column behavior depended on by CTS.
    return slot ? window->getFieldSlotType(slot) : CursorWindow::FIELD_TYPE_NULL;
}

struct WindowBlob { const void* data = nullptr; size_t size = 0; };
template <typename Failure>
static WindowBlob getBlob(CursorWindow* window, int row, int column, Failure fail) {
    LOG_WINDOW("Getting blob for %d,%d from %p", row, column, window);
    CursorWindow::FieldSlot* slot = window->getFieldSlot(row, column);
    if (!slot) {
        String8 msg;
        msg.appendFormat("Couldn't read row %d, col %d from CursorWindow.  "
                "Make sure the Cursor is initialized correctly before accessing data from it.",
                row, column);
        fail(1, msg.string());
        return {};
    }
    int32_t type = window->getFieldSlotType(slot);
    if (type == CursorWindow::FIELD_TYPE_BLOB || type == CursorWindow::FIELD_TYPE_STRING) {
        WindowBlob value;
        value.data = window->getFieldSlotValueBlob(slot, &value.size);
        if (!value.data) fail(0, "Native could not read blob slot");
        return value;
    } else if (type == CursorWindow::FIELD_TYPE_INTEGER) {
        fail(0, "INTEGER data in nativeGetBlob ");
    } else if (type == CursorWindow::FIELD_TYPE_FLOAT) {
        fail(0, "FLOAT data in nativeGetBlob ");
    } else if (type != CursorWindow::FIELD_TYPE_NULL) {
        String8 msg;
        msg.appendFormat("UNKNOWN type %d", type);
        fail(1, msg.string());
    }
    return {};
}

struct WindowString {
    enum Kind { Null, Empty, Utf16, Number } kind = Null;
    String16 text;
    char number[32] = {};
};
template <typename Failure>
static WindowString getString(CursorWindow* window, int row, int column, Failure fail) {
    LOG_WINDOW("Getting string for %d,%d from %p", row, column, window);
    WindowString result;
    CursorWindow::FieldSlot* slot = window->getFieldSlot(row, column);
    if (!slot) {
        String8 msg;
        msg.appendFormat("Couldn't read row %d, col %d from CursorWindow.  "
                "Make sure the Cursor is initialized correctly before accessing data from it.",
                row, column);
        fail(1, msg.string());
        return result;
    }
    int32_t type = window->getFieldSlotType(slot);
    if (type == CursorWindow::FIELD_TYPE_STRING) {
        size_t sizeIncludingNull;
        const char* value = window->getFieldSlotValueString(slot, &sizeIncludingNull);
        if (!value) {
            fail(0, "Native could not read string slot");
            return result;
        }
        if (sizeIncludingNull <= 1) {
            result.kind = WindowString::Empty;
        } else {
            // Original String16 conversion, including embedded NUL and high code points.
            result.text = String16(value, sizeIncludingNull - 1);
            result.kind = WindowString::Utf16;
        }
    } else if (type == CursorWindow::FIELD_TYPE_INTEGER) {
        snprintf(result.number, sizeof(result.number), "%" PRId64, window->getFieldSlotValueLong(slot));
        result.kind = WindowString::Number;
    } else if (type == CursorWindow::FIELD_TYPE_FLOAT) {
        snprintf(result.number, sizeof(result.number), "%g", window->getFieldSlotValueDouble(slot));
        result.kind = WindowString::Number;
    } else if (type == CursorWindow::FIELD_TYPE_BLOB) {
        fail(0, "Unable to convert BLOB to string");
    } else if (type != CursorWindow::FIELD_TYPE_NULL) {
        String8 msg;
        msg.appendFormat("UNKNOWN type %d", type);
        fail(1, msg.string());
    }
    return result;
}

static int getFdCount() {
    char fdpath[PATH_MAX];
    int count = 0;
    snprintf(fdpath, PATH_MAX, "/proc/%d/fd", getpid());
    DIR *dir = opendir(fdpath);
    if (dir != NULL) {
        struct dirent *dirent;
        while ((dirent = readdir(dir))) {
            count++;
        }
        count -= 2; // discount "." and ".."
        closedir(dir);
    }
    return count;
}

#if !defined(NATIVE_SQLITE_RUNTIME)
static struct {
    jfieldID data;
    jfieldID sizeCopied;
} gCharArrayBufferClassInfo;

static jstring gEmptyString;

static void throwExceptionWithRowCol(JNIEnv* env, jint row, jint column) {
    String8 msg;
    msg.appendFormat("Couldn't read row %d, col %d from CursorWindow.  "
            "Make sure the Cursor is initialized correctly before accessing data from it.",
            row, column);
    jniThrowException(env, "java/lang/IllegalStateException", msg.string());
}

static void throwUnknownTypeException(JNIEnv * env, jint type) {
    String8 msg;
    msg.appendFormat("UNKNOWN type %d", type);
    jniThrowException(env, "java/lang/IllegalStateException", msg.string());
}

static jlong nativeCreate(JNIEnv* env, jclass clazz, jstring nameObj, jint cursorWindowSize) {
    status_t status;
    String8 name;
    CursorWindow* window;

    const char* nameStr = env->GetStringUTFChars(nameObj, NULL);
    name.setTo(nameStr);
    env->ReleaseStringUTFChars(nameObj, nameStr);

    if (cursorWindowSize < 0) {
        status = INVALID_OPERATION;
        goto fail;
    }
    status = CursorWindow::create(name, cursorWindowSize, &window);
    if (status || !window) {
        goto fail;
    }

    LOG_WINDOW("nativeInitializeEmpty: window = %p", window);
    return reinterpret_cast<jlong>(window);

fail:
    jniThrowExceptionFmt(env, "android/database/CursorWindowAllocationException",
                         "Could not allocate CursorWindow '%s' of size %d due to error %d.",
                         name.string(), cursorWindowSize, status);
    return 0;
}

static jlong nativeCreateFromParcel(JNIEnv* env, jclass clazz, jobject parcelObj) {
    Parcel* parcel = parcelForJavaObject(env, parcelObj);

    CursorWindow* window;
    status_t status = CursorWindow::createFromParcel(parcel, &window);
    if (status || !window) {
        jniThrowExceptionFmt(env,
                "android/database/CursorWindowAllocationException",
                "Could not create CursorWindow from Parcel due to error %d, process fd count=%d",
                status, getFdCount());
        return 0;
    }

    LOG_WINDOW("nativeInitializeFromBinder: numRows = %d, numColumns = %d, window = %p",
            window->getNumRows(), window->getNumColumns(), window);
    return reinterpret_cast<jlong>(window);
}

static void nativeDispose(JNIEnv* env, jclass clazz, jlong windowPtr) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    if (window) {
        LOG_WINDOW("Closing window %p", window);
        delete window;
    }
}

static jstring nativeGetName(JNIEnv* env, jclass clazz, jlong windowPtr) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    return env->NewStringUTF(window->name().string());
}

static void nativeWriteToParcel(JNIEnv * env, jclass clazz, jlong windowPtr,
        jobject parcelObj) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    Parcel* parcel = parcelForJavaObject(env, parcelObj);

    status_t status = window->writeToParcel(parcel);
    if (status) {
        String8 msg;
        msg.appendFormat("Could not write CursorWindow to Parcel due to error %d.", status);
        jniThrowRuntimeException(env, msg.string());
    }
}

static void nativeClear(JNIEnv * env, jclass clazz, jlong windowPtr) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    LOG_WINDOW("Clearing window %p", window);
    status_t status = window->clear();
    if (status) {
        LOG_WINDOW("Could not clear window. error=%d", status);
    }
}

static jint nativeGetNumRows(JNIEnv* env, jclass clazz, jlong windowPtr) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    return window->getNumRows();
}

static jboolean nativeSetNumColumns(JNIEnv* env, jclass clazz, jlong windowPtr,
        jint columnNum) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    status_t status = window->setNumColumns(columnNum);
    return status == OK;
}

static jboolean nativeAllocRow(JNIEnv* env, jclass clazz, jlong windowPtr) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    status_t status = window->allocRow();
    return status == OK;
}

static void nativeFreeLastRow(JNIEnv* env, jclass clazz, jlong windowPtr) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    window->freeLastRow();
}

static jint nativeGetType(JNIEnv* env, jclass clazz, jlong windowPtr,
        jint row, jint column) {
    return getType(reinterpret_cast<CursorWindow*>(windowPtr), row, column);
}

static jbyteArray nativeGetBlob(JNIEnv* env, jclass clazz, jlong windowPtr,
        jint row, jint column) {
    auto value = getBlob(reinterpret_cast<CursorWindow*>(windowPtr), row, column,
            [=](int kind, const char* message) {
                if (kind == 0) throw_sqlite3_exception(env, message);
                else jniThrowException(env, "java/lang/IllegalStateException", message);
            });
    if (!value.data) return NULL;
    jbyteArray byteArray = env->NewByteArray(value.size);
    if (!byteArray) {
        env->ExceptionClear();
        throw_sqlite3_exception(env, "Native could not create new byte[]");
        return NULL;
    }
    env->SetByteArrayRegion(byteArray, 0, value.size, static_cast<const jbyte*>(value.data));
    return byteArray;
}

static jstring nativeGetString(JNIEnv* env, jclass clazz, jlong windowPtr,
        jint row, jint column) {
    auto value = getString(reinterpret_cast<CursorWindow*>(windowPtr), row, column,
            [=](int kind, const char* message) {
                if (kind == 0) throw_sqlite3_exception(env, message);
                else jniThrowException(env, "java/lang/IllegalStateException", message);
            });
    switch (value.kind) {
        case WindowString::Null: return NULL;
        case WindowString::Empty: return gEmptyString;
        case WindowString::Utf16:
            return env->NewString(reinterpret_cast<const jchar*>(value.text.string()),
                    value.text.size());
        case WindowString::Number: return env->NewStringUTF(value.number);
    }
    return NULL;
}

static jcharArray allocCharArrayBuffer(JNIEnv* env, jobject bufferObj, size_t size) {
    jcharArray dataObj = jcharArray(env->GetObjectField(bufferObj,
            gCharArrayBufferClassInfo.data));
    if (dataObj && size) {
        jsize capacity = env->GetArrayLength(dataObj);
        if (size_t(capacity) < size) {
            env->DeleteLocalRef(dataObj);
            dataObj = NULL;
        }
    }
    if (!dataObj) {
        jsize capacity = size;
        if (capacity < 64) {
            capacity = 64;
        }
        dataObj = env->NewCharArray(capacity); // might throw OOM
        if (dataObj) {
            env->SetObjectField(bufferObj, gCharArrayBufferClassInfo.data, dataObj);
        }
    }
    return dataObj;
}

static void fillCharArrayBufferUTF(JNIEnv* env, jobject bufferObj,
        const char* str, size_t len) {
    ssize_t size = utf8_to_utf16_length(reinterpret_cast<const uint8_t*>(str), len);
    if (size < 0) {
        size = 0; // invalid UTF8 string
    }
    jcharArray dataObj = allocCharArrayBuffer(env, bufferObj, size);
    if (dataObj) {
        if (size) {
            jchar* data = static_cast<jchar*>(env->GetPrimitiveArrayCritical(dataObj, NULL));
            utf8_to_utf16_no_null_terminator(reinterpret_cast<const uint8_t*>(str), len,
                    reinterpret_cast<char16_t*>(data), (size_t) size);
            env->ReleasePrimitiveArrayCritical(dataObj, data, 0);
        }
        env->SetIntField(bufferObj, gCharArrayBufferClassInfo.sizeCopied, size);
    }
}

static void clearCharArrayBuffer(JNIEnv* env, jobject bufferObj) {
    jcharArray dataObj = allocCharArrayBuffer(env, bufferObj, 0);
    if (dataObj) {
        env->SetIntField(bufferObj, gCharArrayBufferClassInfo.sizeCopied, 0);
    }
}

static void nativeCopyStringToBuffer(JNIEnv* env, jclass clazz, jlong windowPtr,
        jint row, jint column, jobject bufferObj) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    LOG_WINDOW("Copying string for %d,%d from %p", row, column, window);

    CursorWindow::FieldSlot* fieldSlot = window->getFieldSlot(row, column);
    if (!fieldSlot) {
        throwExceptionWithRowCol(env, row, column);
        return;
    }

    int32_t type = window->getFieldSlotType(fieldSlot);
    if (type == CursorWindow::FIELD_TYPE_STRING) {
        size_t sizeIncludingNull;
        const char* value = window->getFieldSlotValueString(fieldSlot, &sizeIncludingNull);
        if (sizeIncludingNull > 1) {
            fillCharArrayBufferUTF(env, bufferObj, value, sizeIncludingNull - 1);
        } else {
            clearCharArrayBuffer(env, bufferObj);
        }
    } else if (type == CursorWindow::FIELD_TYPE_INTEGER) {
        int64_t value = window->getFieldSlotValueLong(fieldSlot);
        char buf[32];
        snprintf(buf, sizeof(buf), "%" PRId64, value);
        fillCharArrayBufferUTF(env, bufferObj, buf, strlen(buf));
    } else if (type == CursorWindow::FIELD_TYPE_FLOAT) {
        double value = window->getFieldSlotValueDouble(fieldSlot);
        char buf[32];
        snprintf(buf, sizeof(buf), "%g", value);
        fillCharArrayBufferUTF(env, bufferObj, buf, strlen(buf));
    } else if (type == CursorWindow::FIELD_TYPE_NULL) {
        clearCharArrayBuffer(env, bufferObj);
    } else if (type == CursorWindow::FIELD_TYPE_BLOB) {
        throw_sqlite3_exception(env, "Unable to convert BLOB to string");
    } else {
        throwUnknownTypeException(env, type);
    }
}

#endif // Java-only window entry points

template <typename Failure>
static int64_t getLong(CursorWindow* window, int row, int column, Failure fail) {
    LOG_WINDOW("Getting long for %d,%d from %p", row, column, window);

    CursorWindow::FieldSlot* fieldSlot = window->getFieldSlot(row, column);
    if (!fieldSlot) {
        String8 msg;
        msg.appendFormat("Couldn't read row %d, col %d from CursorWindow.  "
                "Make sure the Cursor is initialized correctly before accessing data from it.",
                row, column);
        fail(1, msg.string());
        return 0;
    }

    int32_t type = window->getFieldSlotType(fieldSlot);
    if (type == CursorWindow::FIELD_TYPE_INTEGER) {
        return window->getFieldSlotValueLong(fieldSlot);
    } else if (type == CursorWindow::FIELD_TYPE_STRING) {
        size_t sizeIncludingNull;
        const char* value = window->getFieldSlotValueString(fieldSlot, &sizeIncludingNull);
        return sizeIncludingNull > 1 ? strtoll(value, NULL, 0) : 0L;
    } else if (type == CursorWindow::FIELD_TYPE_FLOAT) {
        return int64_t(window->getFieldSlotValueDouble(fieldSlot));
    } else if (type == CursorWindow::FIELD_TYPE_NULL) {
        return 0;
    } else if (type == CursorWindow::FIELD_TYPE_BLOB) {
        fail(0, "Unable to convert BLOB to long");
        return 0;
    } else {
        String8 msg;
        msg.appendFormat("UNKNOWN type %d", type);
        fail(1, msg.string());
        return 0;
    }
}

#if defined(NATIVE_SQLITE_RUNTIME)
using NativeWindowFailure = void (*)(void*, int, const char*);
// ABI-INTEROP: nativeGetDouble
extern "C" double native_cursor_window_double(CursorWindow* window, int32_t row, int32_t column,
        void* context, NativeWindowFailure failure) {
    CursorWindow::FieldSlot* slot = window->getFieldSlot(row, column);
    if (!slot) {
        String8 message;
        message.appendFormat("Couldn't read row %d, col %d from CursorWindow.  "
                "Make sure the Cursor is initialized correctly before accessing data from it.", row, column);
        failure(context, 1, message.string());
        return 0.0;
    }
    const int32_t type = window->getFieldSlotType(slot);
    if (type == CursorWindow::FIELD_TYPE_FLOAT) return window->getFieldSlotValueDouble(slot);
    if (type == CursorWindow::FIELD_TYPE_STRING) {
        size_t size;
        const char* value = window->getFieldSlotValueString(slot, &size);
        return size > 1 ? strtod(value, nullptr) : 0.0;
    }
    if (type == CursorWindow::FIELD_TYPE_INTEGER) return double(window->getFieldSlotValueLong(slot));
    if (type == CursorWindow::FIELD_TYPE_NULL) return 0.0;
    if (type == CursorWindow::FIELD_TYPE_BLOB) failure(context, 0, "Unable to convert BLOB to double");
    else {
        String8 message;
        message.appendFormat("UNKNOWN type %d", type);
        failure(context, 1, message.string());
    }
    return 0.0;
}
// ABI-INTEROP: nativeCreateFromParcel
extern "C" CursorWindow* native_cursor_window_read_parcel(AParcel* source,
        void* context, NativeWindowFailure failure) {
    CursorWindow* window = nullptr;
    status_t status = CursorWindow::createFromParcel(AParcel_viewPlatformParcel(source), &window);
    if (status || !window) {
        String8 message;
        message.appendFormat("Could not create CursorWindow from Parcel due to error %d, process fd count=%d",
                status, getFdCount());
        failure(context, 2, message.string());
        return nullptr;
    }
    return window;
}
// ABI-INTEROP: nativeWriteToParcel
extern "C" void native_cursor_window_write_parcel(CursorWindow* window, AParcel* destination,
        void* context, NativeWindowFailure failure) {
    status_t status = window->writeToParcel(AParcel_viewPlatformParcel(destination));
    if (status) {
        String8 message;
        message.appendFormat("Could not write CursorWindow to Parcel due to error %d.", status);
        failure(context, 3, message.string());
    }
}
// ABI-INTEROP: nativeSetNumColumns
extern "C" bool native_cursor_window_set_columns(CursorWindow* window, int32_t columns) {
    return window->setNumColumns(columns) == OK;
}
// ABI-INTEROP: nativeAllocRow
extern "C" bool native_cursor_window_alloc_row(CursorWindow* window) {
    return window->allocRow() == OK;
}
// ABI-INTEROP: nativeFreeLastRow
extern "C" void native_cursor_window_free_last_row(CursorWindow* window) {
    window->freeLastRow();
}
// ABI-INTEROP: nativePutNull
extern "C" bool native_cursor_window_put_null(CursorWindow* window, int32_t row, int32_t column) {
    return window->putNull(row, column) == OK;
}
// ABI-INTEROP: nativePutLong
extern "C" bool native_cursor_window_put_long(CursorWindow* window, int64_t value,
        int32_t row, int32_t column) {
    return window->putLong(row, column, value) == OK;
}
// ABI-INTEROP: nativePutDouble
extern "C" bool native_cursor_window_put_double(CursorWindow* window, double value,
        int32_t row, int32_t column) {
    return window->putDouble(row, column, value) == OK;
}
// ABI-INTEROP: nativePutBlob
extern "C" bool native_cursor_window_put_blob(CursorWindow* window, const void* value, size_t length,
        int32_t row, int32_t column) {
    return window->putBlob(row, column, value, length) == OK;
}
// ABI-INTEROP: nativePutString
extern "C" bool native_cursor_window_put_string(CursorWindow* window, const char16_t* value,
        size_t length, int32_t row, int32_t column) {
    // Match this tree's GetStringUTFLength/GetStringUTFChars, not ordinary String8:
    // U+0000 is C0 80, valid pairs are four bytes, isolated surrogates stay three
    // bytes (ART jni_internal.cc's false/true/false flags). The existing shared
    // codec owns that algorithm; the terminating NUL is included only in the slot size.
    const auto* units = reinterpret_cast<const uint16_t*>(value);
    const size_t bytes = native_platform_string_encoded_length(units, length);
    std::unique_ptr<char[]> text(new char[bytes + 1]);
    // GetStringUTFChars uses the same new[]/fatal allocation boundary on this tree.
    LOG_ALWAYS_FATAL_IF(text == nullptr, "CursorWindow GetStringUTFChars allocation failed");
    native_platform_string_encode(units, length, text.get());
    return window->putString(row, column, text.get(), bytes + 1) == OK;
}
extern "C" CursorWindow* native_cursor_window_create(const char* name, int size,
        void* context, NativeWindowFailure failure) {
    CursorWindow* window = nullptr;
    status_t status = size < 0 ? INVALID_OPERATION : CursorWindow::create(String8(name), size, &window);
    if (status || !window) {
        String8 msg;
        msg.appendFormat("Could not allocate CursorWindow '%s' of size %d due to error %d.",
                name, size, status);
        failure(context, 2, msg.string());
        return nullptr;
    }
    return window;
}
extern "C" void native_cursor_window_delete(CursorWindow* window) { delete window; }
// ABI-INTEROP: nativeGetName
extern "C" void native_cursor_window_name(CursorWindow* window, void* output,
        void (*receive)(void*, const char16_t*, size_t)) {
    String16 name(window->name());
    receive(output, name.string(), name.size());
}
extern "C" uint32_t native_cursor_window_rows(CursorWindow* window) { return window->getNumRows(); }
extern "C" void native_cursor_window_clear(CursorWindow* window) { window->clear(); }
extern "C" int64_t native_cursor_window_long(CursorWindow* window, int row, int column,
        void* context, NativeWindowFailure failure) {
    return getLong(window, row, column, [=](int kind, const char* message) {
        failure(context, kind, message);
    });
}
extern "C" int32_t native_cursor_window_type(CursorWindow* window, int row, int column) {
    return getType(window, row, column);
}
extern "C" void native_cursor_window_blob(CursorWindow* window, int row, int column,
        void* context, void (*receive)(void*, const void*, size_t), NativeWindowFailure failure) {
    auto value = getBlob(window, row, column, [=](int kind, const char* message) {
        failure(context, kind, message);
    });
    receive(context, value.data, value.size);
}
extern "C" void native_cursor_window_string(CursorWindow* window, int row, int column,
        void* context, void (*receive)(void*, const char16_t*, size_t), NativeWindowFailure failure) {
    auto value = getString(window, row, column, [=](int kind, const char* message) {
        failure(context, kind, message);
    });
    if (value.kind == WindowString::Null) {
        receive(context, nullptr, 0);
    } else if (value.kind == WindowString::Number) {
        String16 number(value.number);
        receive(context, number.string(), number.size());
    } else {
        receive(context, value.text.string(), value.text.size());
    }
}
#else
static jlong nativeGetLong(JNIEnv* env, jclass clazz, jlong windowPtr, jint row, jint column) {
    return getLong(reinterpret_cast<CursorWindow*>(windowPtr), row, column,
            [=](int kind, const char* message) {
                if (kind == 0) throw_sqlite3_exception(env, message);
                else jniThrowException(env, "java/lang/IllegalStateException", message);
            });
}

static jdouble nativeGetDouble(JNIEnv* env, jclass clazz, jlong windowPtr,
        jint row, jint column) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    LOG_WINDOW("Getting double for %d,%d from %p", row, column, window);

    CursorWindow::FieldSlot* fieldSlot = window->getFieldSlot(row, column);
    if (!fieldSlot) {
        throwExceptionWithRowCol(env, row, column);
        return 0.0;
    }

    int32_t type = window->getFieldSlotType(fieldSlot);
    if (type == CursorWindow::FIELD_TYPE_FLOAT) {
        return window->getFieldSlotValueDouble(fieldSlot);
    } else if (type == CursorWindow::FIELD_TYPE_STRING) {
        size_t sizeIncludingNull;
        const char* value = window->getFieldSlotValueString(fieldSlot, &sizeIncludingNull);
        return sizeIncludingNull > 1 ? strtod(value, NULL) : 0.0;
    } else if (type == CursorWindow::FIELD_TYPE_INTEGER) {
        return jdouble(window->getFieldSlotValueLong(fieldSlot));
    } else if (type == CursorWindow::FIELD_TYPE_NULL) {
        return 0.0;
    } else if (type == CursorWindow::FIELD_TYPE_BLOB) {
        throw_sqlite3_exception(env, "Unable to convert BLOB to double");
        return 0.0;
    } else {
        throwUnknownTypeException(env, type);
        return 0.0;
    }
}

static jboolean nativePutBlob(JNIEnv* env, jclass clazz, jlong windowPtr,
        jbyteArray valueObj, jint row, jint column) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    jsize len = env->GetArrayLength(valueObj);

    void* value = env->GetPrimitiveArrayCritical(valueObj, NULL);
    status_t status = window->putBlob(row, column, value, len);
    env->ReleasePrimitiveArrayCritical(valueObj, value, JNI_ABORT);

    if (status) {
        LOG_WINDOW("Failed to put blob. error=%d", status);
        return false;
    }

    LOG_WINDOW("%d,%d is BLOB with %u bytes", row, column, len);
    return true;
}

static jboolean nativePutString(JNIEnv* env, jclass clazz, jlong windowPtr,
        jstring valueObj, jint row, jint column) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);

    size_t sizeIncludingNull = env->GetStringUTFLength(valueObj) + 1;
    const char* valueStr = env->GetStringUTFChars(valueObj, NULL);
    if (!valueStr) {
        LOG_WINDOW("value can't be transferred to UTFChars");
        return false;
    }
    status_t status = window->putString(row, column, valueStr, sizeIncludingNull);
    env->ReleaseStringUTFChars(valueObj, valueStr);

    if (status) {
        LOG_WINDOW("Failed to put string. error=%d", status);
        return false;
    }

    LOG_WINDOW("%d,%d is TEXT with %zu bytes", row, column, sizeIncludingNull);
    return true;
}

static jboolean nativePutLong(JNIEnv* env, jclass clazz, jlong windowPtr,
        jlong value, jint row, jint column) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    status_t status = window->putLong(row, column, value);

    if (status) {
        LOG_WINDOW("Failed to put long. error=%d", status);
        return false;
    }

    LOG_WINDOW("%d,%d is INTEGER %" PRId64, row, column, value);
    return true;
}

static jboolean nativePutDouble(JNIEnv* env, jclass clazz, jlong windowPtr,
        jdouble value, jint row, jint column) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    status_t status = window->putDouble(row, column, value);

    if (status) {
        LOG_WINDOW("Failed to put double. error=%d", status);
        return false;
    }

    LOG_WINDOW("%d,%d is FLOAT %lf", row, column, value);
    return true;
}

static jboolean nativePutNull(JNIEnv* env, jclass clazz, jlong windowPtr,
        jint row, jint column) {
    CursorWindow* window = reinterpret_cast<CursorWindow*>(windowPtr);
    status_t status = window->putNull(row, column);

    if (status) {
        LOG_WINDOW("Failed to put null. error=%d", status);
        return false;
    }

    LOG_WINDOW("%d,%d is NULL", row, column);
    return true;
}

static const JNINativeMethod sMethods[] =
{
    /* name, signature, funcPtr */
    { "nativeCreate", "(Ljava/lang/String;I)J",
            (void*)nativeCreate },
    { "nativeCreateFromParcel", "(Landroid/os/Parcel;)J",
            (void*)nativeCreateFromParcel },
    { "nativeDispose", "(J)V",
            (void*)nativeDispose },
    { "nativeWriteToParcel", "(JLandroid/os/Parcel;)V",
            (void*)nativeWriteToParcel },

    { "nativeGetName", "(J)Ljava/lang/String;",
            (void*)nativeGetName },
    { "nativeGetBlob", "(JII)[B",
            (void*)nativeGetBlob },
    { "nativeGetString", "(JII)Ljava/lang/String;",
            (void*)nativeGetString },
    { "nativeCopyStringToBuffer", "(JIILandroid/database/CharArrayBuffer;)V",
            (void*)nativeCopyStringToBuffer },
    { "nativePutBlob", "(J[BII)Z",
            (void*)nativePutBlob },
    { "nativePutString", "(JLjava/lang/String;II)Z",
            (void*)nativePutString },

    // ------- @FastNative below here ----------------------
    { "nativeClear", "(J)V",
            (void*)nativeClear },
    { "nativeGetNumRows", "(J)I",
            (void*)nativeGetNumRows },
    { "nativeSetNumColumns", "(JI)Z",
            (void*)nativeSetNumColumns },
    { "nativeAllocRow", "(J)Z",
            (void*)nativeAllocRow },
    { "nativeFreeLastRow", "(J)V",
            (void*)nativeFreeLastRow },
    { "nativeGetType", "(JII)I",
            (void*)nativeGetType },
    { "nativeGetLong", "(JII)J",
            (void*)nativeGetLong },
    { "nativeGetDouble", "(JII)D",
            (void*)nativeGetDouble },

    { "nativePutLong", "(JJII)Z",
            (void*)nativePutLong },
    { "nativePutDouble", "(JDII)Z",
            (void*)nativePutDouble },
    { "nativePutNull", "(JII)Z",
            (void*)nativePutNull },
};

int register_android_database_CursorWindow(JNIEnv* env)
{
    jclass clazz = FindClassOrDie(env, "android/database/CharArrayBuffer");

    gCharArrayBufferClassInfo.data = GetFieldIDOrDie(env, clazz, "data", "[C");
    gCharArrayBufferClassInfo.sizeCopied = GetFieldIDOrDie(env, clazz, "sizeCopied", "I");

    gEmptyString = MakeGlobalRefOrDie(env, env->NewStringUTF(""));

    return RegisterMethodsOrDie(env, "android/database/CursorWindow", sMethods, NELEM(sMethods));
}

#endif // NATIVE_SQLITE_RUNTIME

} // namespace android
