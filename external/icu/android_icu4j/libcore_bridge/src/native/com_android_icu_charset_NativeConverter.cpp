/**
*******************************************************************************
* Copyright (C) 1996-2006, International Business Machines Corporation and    *
* others. All Rights Reserved.                                                *
*******************************************************************************
*
*
*******************************************************************************
*/
/*
 * (C) Copyright IBM Corp. 2000 - All Rights Reserved
 *  A JNI wrapper to ICU native converter Interface
 * @author: Ram Viswanadha
 */

#define LOG_TAG "NativeConverter"

#include <stdlib.h>
#include <string.h>

#include <memory>
#include <string>
#include <vector>
#include "ustrenum.h"

#if !defined(NATIVE_CHARSET_CONVERTER)
#include <android/log.h>
#include <nativehelper/JNIHelp.h>
#include <nativehelper/ScopedLocalRef.h>
#include <nativehelper/ScopedPrimitiveArray.h>
#include <nativehelper/ScopedStringChars.h>
#include <nativehelper/ScopedUtfChars.h>
#include <nativehelper/jni_macros.h>

#include "IcuUtilities.h"
#include "JniConstants.h"
#endif
#include "unicode/ucnv.h"
#include "unicode/ucnv_cb.h"
#include "unicode/uniset.h"
#include "unicode/ustring.h"
#include "unicode/utypes.h"

#define NativeConverter_REPORT 0
#define NativeConverter_IGNORE 1
#define NativeConverter_REPLACE 2

#define MAX_REPLACEMENT_LENGTH 32 // equivalent to UCNV_ERROR_BUFFER_LENGTH

struct DecoderCallbackContext {
    UChar replacementChars[MAX_REPLACEMENT_LENGTH];
    size_t replacementCharCount;
    UConverterToUCallback onUnmappableInput;
    UConverterToUCallback onMalformedInput;
};

struct EncoderCallbackContext {
    char replacementBytes[MAX_REPLACEMENT_LENGTH];
    size_t replacementByteCount;
    UConverterFromUCallback onUnmappableInput;
    UConverterFromUCallback onMalformedInput;
};

// Original NativeConverter encoding core: JNI and Native products use the same conversion,
// offset accounting and invalid-character reporting. No JNI types cross this boundary.
static UErrorCode encodeChars(UConverter* cnv, const UChar* source, int32_t sourceEnd,
        char* target, int32_t targetEnd, int32_t* data, bool flush) {
    // Do the conversion.
    int32_t* sourceOffset = &data[0];
    int32_t* targetOffset = &data[1];
    const UChar* mySource = source + *sourceOffset;
    const UChar* mySourceLimit= reinterpret_cast<const UChar*>(source) + sourceEnd;
    char* cTarget = reinterpret_cast<char*>(target + *targetOffset);
    const char* cTargetLimit = reinterpret_cast<const char*>(target + targetEnd);
    UErrorCode errorCode = U_ZERO_ERROR;
    ucnv_fromUnicode(cnv, &cTarget, cTargetLimit, reinterpret_cast<const UChar**>(&mySource), mySourceLimit, NULL, (UBool) flush, &errorCode);
    *sourceOffset = (mySource - source) - *sourceOffset;
    *targetOffset = (reinterpret_cast<char*>(cTarget) - target);

    // If there was an error, count the problematic characters.
    if (errorCode == U_ILLEGAL_CHAR_FOUND || errorCode == U_INVALID_CHAR_FOUND ||
        errorCode == U_TRUNCATED_CHAR_FOUND) {
        int8_t invalidUCharCount = 32;
        UChar invalidUChars[32];
        UErrorCode minorErrorCode = U_ZERO_ERROR;
        ucnv_getInvalidUChars(cnv, invalidUChars, &invalidUCharCount, &minorErrorCode);
        if (U_SUCCESS(minorErrorCode)) {
            data[2] = invalidUCharCount;
        }
    }

    return errorCode;
}

// Original NativeConverter decode body, shared by JNI and the Native decoder owner.
// Unlike encodeChars, targetOffset is a DELTA, and invalid bytes remain consumed.
static UErrorCode decodeBytes(UConverter* cnv, const char* source, int32_t sourceEnd,
        UChar* target, int32_t targetEnd, int32_t* data, bool flush) {
    int32_t* sourceOffset = &data[0];
    int32_t* targetOffset = &data[1];
    const char* mySource = source + *sourceOffset;
    const char* mySourceLimit = source + sourceEnd;
    UChar* cTarget = target + *targetOffset;
    const UChar* cTargetLimit = target + targetEnd;
    UErrorCode errorCode = U_ZERO_ERROR;
    ucnv_toUnicode(cnv, &cTarget, cTargetLimit, &mySource, mySourceLimit, NULL, flush, &errorCode);
    *sourceOffset = mySource - source - *sourceOffset;
    *targetOffset = cTarget - target - *targetOffset;
    if (errorCode == U_ILLEGAL_CHAR_FOUND || errorCode == U_INVALID_CHAR_FOUND ||
        errorCode == U_TRUNCATED_CHAR_FOUND) {
        int8_t invalidByteCount = 32;
        char invalidBytes[32] = {'\0'};
        UErrorCode minorErrorCode = U_ZERO_ERROR;
        ucnv_getInvalidChars(cnv, invalidBytes, &invalidByteCount, &minorErrorCode);
        if (U_SUCCESS(minorErrorCode)) data[2] = invalidByteCount;
    }
    return errorCode;
}

struct CharsetEncoderFailure {
    int32_t kind;  // 0 success; 1 IllegalArgument; 2 ArrayIndexOutOfBounds;
                   // 3 UnsupportedOperation; 4 Arithmetic; 5 RuntimeException.
    const char* operation;
    const char* errorName;
};
static void encoderFailure(const char* operation, UErrorCode status,
        CharsetEncoderFailure* failure) {
    *failure = {};
    if (U_SUCCESS(status)) return;
    int32_t kind = 5;
    if (status == U_ILLEGAL_ARGUMENT_ERROR) kind = 1;
    else if (status == U_INDEX_OUTOFBOUNDS_ERROR || status == U_BUFFER_OVERFLOW_ERROR) kind = 2;
    else if (status == U_UNSUPPORTED_ERROR) kind = 3;
    else if (status == U_FORMAT_INEXACT_ERROR) kind = 4;
    *failure = {kind, operation, u_errorName(status)};
}

// Name discovery stays in the original NativeConverter implementation for both products.
struct CharsetNameFailure {
    int32_t code;
    int32_t stage; // 1 openStandardNames, 2 count, 3 snext
    CharsetEncoderFailure declaration;
};
static void charsetNameFailure(CharsetNameFailure* failure, UErrorCode status, int32_t stage) {
    failure->code = status;
    failure->stage = stage;
    const char* operation = stage == 1 ? "ucnv_openStandardNames" :
            stage == 2 ? "StringEnumeration::count" : "StringEnumeration::snext";
    encoderFailure(operation, status, &failure->declaration);
}
static bool collectStandardNamesValue(const char* canonicalName, const char* standard,
                                     std::vector<std::string>& result, CharsetNameFailure* failure) {
    UErrorCode status = U_ZERO_ERROR;
    icu::UStringEnumeration e(ucnv_openStandardNames(canonicalName, standard, &status));
    if (U_FAILURE(status)) { charsetNameFailure(failure, status, 1); return false; }
    int32_t count = e.count(status);
    if (U_FAILURE(status)) { charsetNameFailure(failure, status, 2); return false; }
    for (int32_t i = 0; i < count; ++i) {
        const icu::UnicodeString* string = e.snext(status);
        if (U_FAILURE(status)) { charsetNameFailure(failure, status, 3); return false; }
        std::string s;
        string->toUTF8String(s);
        if (s.find_first_of("+,") == std::string::npos) result.push_back(s);
    }
    return true;
}

static const char* getICUCanonicalName(const char* name) {
  UErrorCode error = U_ZERO_ERROR;
  const char* canonicalName = NULL;
  if ((canonicalName = ucnv_getCanonicalName(name, "MIME", &error)) != NULL) {
    return canonicalName;
  } else if ((canonicalName = ucnv_getCanonicalName(name, "IANA", &error)) != NULL) {
    return canonicalName;
  } else if ((canonicalName = ucnv_getCanonicalName(name, "", &error)) != NULL) {
    return canonicalName;
  } else if ((canonicalName = ucnv_getAlias(name, 0, &error)) != NULL) {
    // We have some aliases in the form x-blah .. match those first.
    return canonicalName;
  } else if (strstr(name, "x-") == name) {
    // Check if the converter can be opened with the name given.
    error = U_ZERO_ERROR;
    icu::LocalUConverterPointer cnv(ucnv_open(name + 2, &error));
    if (U_SUCCESS(error)) {
      return name + 2;
    }
  }
  return NULL;
}

// If a charset listed in the IANA Charset Registry is supported by an implementation
// of the Java platform then its canonical name must be the name listed in the registry.
// Many charsets are given more than one name in the registry, in which case the registry
// identifies one of the names as MIME-preferred. If a charset has more than one registry
// name then its canonical name must be the MIME-preferred name and the other names in
// the registry must be valid aliases. If a supported charset is not listed in the IANA
// registry then its canonical name must begin with one of the strings "X-" or "x-".
static std::string getJavaCanonicalNameValue(const char* icuCanonicalName) {
  UErrorCode status = U_ZERO_ERROR;

  // Check to see if this is a well-known MIME or IANA name.
  const char* cName = NULL;
  if ((cName = ucnv_getStandardName(icuCanonicalName, "MIME", &status)) != NULL) {
    return cName;
  } else if ((cName = ucnv_getStandardName(icuCanonicalName, "IANA", &status)) != NULL) {
    return cName;
  }

  // Check to see if an alias already exists with "x-" prefix, if yes then
  // make that the canonical name.
  int32_t aliasCount = ucnv_countAliases(icuCanonicalName, &status);
  for (int i = 0; i < aliasCount; ++i) {
    const char* name = ucnv_getAlias(icuCanonicalName, i, &status);
    if (name != NULL && name[0] == 'x' && name[1] == '-') {
      return name;
    }
  }

  // As a last resort, prepend "x-" to any alias and make that the canonical name.
  status = U_ZERO_ERROR;
  const char* name = ucnv_getStandardName(icuCanonicalName, "UTR22", &status);
  if (name == NULL && strchr(icuCanonicalName, ',') != NULL) {
    name = ucnv_getAlias(icuCanonicalName, 1, &status);
  }
  // If there is no UTR22 canonical name then just return the original name.
  if (name == NULL) {
    name = icuCanonicalName;
  }
  std::unique_ptr<char[]> result(new char[2 + strlen(name) + 1]);
  strcpy(&result[0], "x-");
  strcat(&result[0], name);
  return &result[0];
}

// Returns a canonical ICU converter name which may have a version number appended to it, based on
// the normal canonical name. This is used to determine the actual native converter to use (the
// normal unversioned name is used to determine the aliases and the Java name).
static char const * getVersionedIcuCanonicalName(char const * icuCanonicalName) {
  if (strcmp(icuCanonicalName, "UTF-16") == 0) {
    // The ICU UTF-16 converter encodes strings as platform-endian bytes with a BOM. The
    // UTF-16,version=2 one encodes as big-endian with a BOM, as what the Charset javadoc requires.
    return "UTF-16,version=2";
  } else {
    return icuCanonicalName;
  }
}
#if !defined(NATIVE_CHARSET_CONVERTER)
static UConverter* toUConverter(jlong address) {
    return reinterpret_cast<UConverter*>(static_cast<uintptr_t>(address));
}
static jstring getJavaCanonicalName(JNIEnv* env, const char* name) {
    return env->NewStringUTF(getJavaCanonicalNameValue(name).c_str());
}
static bool collectStandardNames(JNIEnv* env, const char* canonicalName, const char* standard,
                                 std::vector<std::string>& result) {
    CharsetNameFailure failure{};
    if (collectStandardNamesValue(canonicalName, standard, result, &failure)) return true;
    const char* operation = failure.stage == 1 ? "ucnv_openStandardNames" :
            failure.stage == 2 ? "StringEnumeration::count" : "StringEnumeration::snext";
    maybeThrowIcuException(env, operation, static_cast<UErrorCode>(failure.code));
    return false;
}

static jlong NativeConverter_openConverter(JNIEnv* env, jclass, jstring converterName) {
    ScopedUtfChars converterNameChars(env, converterName);
    if (converterNameChars.c_str() == NULL) {
        // Extra debugging check that we do have an exception if the we could not
        // create a string. See b/62612946.
        if (env->ExceptionCheck()) {
            return 0;
        }
        maybeThrowIcuException(env, "openConverter", U_ILLEGAL_ARGUMENT_ERROR);
        return 0;
    }
    UErrorCode status = U_ZERO_ERROR;
    UConverter* cnv = ucnv_open(converterNameChars.c_str(), &status);
    maybeThrowIcuException(env, "ucnv_open", status);
    if (env->ExceptionCheck()) {
        return 0;
    }
    if (cnv == NULL) {
        // Extra debugging exception in case cnv is null but ICU did not report
        // an error. See b/62612946.
        maybeThrowIcuException(env, "openConverter", U_ILLEGAL_ARGUMENT_ERROR);
        return 0;
    }
    return reinterpret_cast<uintptr_t>(cnv);
}

static void NativeConverter_closeConverter(JNIEnv*, jclass, jlong address) {
    ucnv_close(toUConverter(address));
}

static bool shouldCodecThrow(jboolean flush, UErrorCode error) {
    if (flush) {
        return (error != U_BUFFER_OVERFLOW_ERROR && error != U_TRUNCATED_CHAR_FOUND);
    } else {
        return (error != U_BUFFER_OVERFLOW_ERROR && error != U_INVALID_CHAR_FOUND && error != U_ILLEGAL_CHAR_FOUND);
    }
}

static jint NativeConverter_encode(JNIEnv* env, jclass, jlong address,
        jcharArray source, jint sourceEnd, jbyteArray target, jint targetEnd,
        jintArray data, jboolean flush) {

    UConverter* cnv = toUConverter(address);
    if (cnv == NULL) {
        maybeThrowIcuException(env, "toUConverter", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    ScopedCharArrayRO uSource(env, source);
    if (uSource.get() == NULL) {
        maybeThrowIcuException(env, "uSource", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    ScopedByteArrayRW uTarget(env, target);
    if (uTarget.get() == NULL) {
        maybeThrowIcuException(env, "uTarget", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    ScopedIntArrayRW myData(env, data);
    if (myData.get() == NULL) {
        maybeThrowIcuException(env, "myData", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }

    UErrorCode errorCode = encodeChars(cnv, reinterpret_cast<const UChar*>(uSource.get()), sourceEnd,
            reinterpret_cast<char*>(uTarget.get()), targetEnd, myData.get(), flush);

    // Managed code handles some cases; throw all other errors.
    if (shouldCodecThrow(flush, errorCode)) {
        maybeThrowIcuException(env, "ucnv_fromUnicode", errorCode);
    }
    return errorCode;
}

static jint NativeConverter_decode(JNIEnv* env, jclass, jlong address,
        jbyteArray source, jint sourceEnd, jcharArray target, jint targetEnd,
        jintArray data, jboolean flush) {

    UConverter* cnv = toUConverter(address);
    if (cnv == NULL) {
        maybeThrowIcuException(env, "toUConverter", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    ScopedByteArrayRO uSource(env, source);
    if (uSource.get() == NULL) {
        maybeThrowIcuException(env, "uSource", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    ScopedCharArrayRW uTarget(env, target);
    if (uTarget.get() == NULL) {
        maybeThrowIcuException(env, "uTarget", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    ScopedIntArrayRW myData(env, data);
    if (myData.get() == NULL) {
        maybeThrowIcuException(env, "myData", U_ILLEGAL_ARGUMENT_ERROR);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }

    UErrorCode errorCode = decodeBytes(cnv, reinterpret_cast<const char*>(uSource.get()),
            sourceEnd, reinterpret_cast<UChar*>(uTarget.get()), targetEnd, myData.get(), flush);

    // Managed code handles some cases; throw all other errors.
    if (shouldCodecThrow(flush, errorCode)) {
        maybeThrowIcuException(env, "ucnv_toUnicode", errorCode);
    }
    return errorCode;
}

static void NativeConverter_resetByteToChar(JNIEnv*, jclass, jlong address) {
    UConverter* cnv = toUConverter(address);
    if (cnv) {
        ucnv_resetToUnicode(cnv);
    }
}

static void NativeConverter_resetCharToByte(JNIEnv*, jclass, jlong address) {
    UConverter* cnv = toUConverter(address);
    if (cnv) {
        ucnv_resetFromUnicode(cnv);
    }
}

static jint NativeConverter_getMaxBytesPerChar(JNIEnv*, jclass, jlong address) {
    UConverter* cnv = toUConverter(address);
    return (cnv != NULL) ? ucnv_getMaxCharSize(cnv) : -1;
}

static jfloat NativeConverter_getAveBytesPerChar(JNIEnv*, jclass, jlong address) {
    UConverter* cnv = toUConverter(address);
    return (cnv != NULL) ? ((ucnv_getMaxCharSize(cnv) + ucnv_getMinCharSize(cnv)) / 2.0) : -1;
}

static jobjectArray NativeConverter_getAvailableCharsetNames(JNIEnv* env, jclass) {
    int32_t num = ucnv_countAvailable();
    jobjectArray result = env->NewObjectArray(num, JniConstants::GetStringClass(env), NULL);
    if (result == NULL) {
        return NULL;
    }
    for (int i = 0; i < num; ++i) {
        const char* name = ucnv_getAvailableName(i);
        ScopedLocalRef<jstring> javaCanonicalName(env, getJavaCanonicalName(env, name));
        if (javaCanonicalName.get() == NULL) {
            return NULL;
        }
        env->SetObjectArrayElement(result, i, javaCanonicalName.get());
        if (env->ExceptionCheck()) {
            return NULL;
        }
    }
    return result;
}

#endif

static void CHARSET_ENCODER_CALLBACK(const void* rawContext, UConverterFromUnicodeArgs* args,
        const UChar* codeUnits, int32_t length, UChar32 codePoint, UConverterCallbackReason reason,
        UErrorCode* status) {
    if (!rawContext) {
        return;
    }
    const EncoderCallbackContext* ctx = reinterpret_cast<const EncoderCallbackContext*>(rawContext);
    switch(reason) {
    case UCNV_UNASSIGNED:
        ctx->onUnmappableInput(ctx, args, codeUnits, length, codePoint, reason, status);
        return;
    case UCNV_ILLEGAL:
    case UCNV_IRREGULAR:
        ctx->onMalformedInput(ctx, args, codeUnits, length, codePoint, reason, status);
        return;
    case UCNV_CLOSE:
        delete ctx;
        return;
    default:
        *status = U_ILLEGAL_ARGUMENT_ERROR;
        return;
    }
}

static void encoderReplaceCallback(const void* rawContext,
        UConverterFromUnicodeArgs* fromArgs, const UChar*, int32_t, UChar32,
        UConverterCallbackReason, UErrorCode * err) {
    if (rawContext == NULL) {
        return;
    }
    const EncoderCallbackContext* context = reinterpret_cast<const EncoderCallbackContext*>(rawContext);
    *err = U_ZERO_ERROR;
    ucnv_cbFromUWriteBytes(fromArgs, context->replacementBytes, context->replacementByteCount, 0, err);
}

static UConverterFromUCallback getFromUCallback(int32_t mode) {
    switch(mode) {
    case NativeConverter_IGNORE: return UCNV_FROM_U_CALLBACK_SKIP;
    case NativeConverter_REPLACE: return encoderReplaceCallback;
    case NativeConverter_REPORT: return UCNV_FROM_U_CALLBACK_STOP;
    }
    abort();
}

#if !defined(NATIVE_CHARSET_CONVERTER)
static void NativeConverter_setCallbackEncode(JNIEnv* env, jclass, jlong address,
        jint onMalformedInput, jint onUnmappableInput, jbyteArray javaReplacement) {
    UConverter* cnv = toUConverter(address);
    if (cnv == NULL) {
        maybeThrowIcuException(env, "toUConverter", U_ILLEGAL_ARGUMENT_ERROR);
        return;
    }

    UConverterFromUCallback oldCallback = NULL;
    const void* oldCallbackContext = NULL;
    ucnv_getFromUCallBack(cnv, &oldCallback, const_cast<const void**>(&oldCallbackContext));

    EncoderCallbackContext* callbackContext = const_cast<EncoderCallbackContext*>(
            reinterpret_cast<const EncoderCallbackContext*>(oldCallbackContext));
    // Hold the reference to any new callbackContext we create in a unique_ptr
    // so that the default behavior is to collect it automatically if we exit
    // early.
    std::unique_ptr<EncoderCallbackContext> callbackContextDeleter;
    if (callbackContext == NULL) {
        callbackContext = new EncoderCallbackContext;
        callbackContextDeleter.reset(callbackContext);
    }

    callbackContext->onMalformedInput = getFromUCallback(onMalformedInput);
    callbackContext->onUnmappableInput = getFromUCallback(onUnmappableInput);

    ScopedByteArrayRO replacementBytes(env, javaReplacement);
    if (replacementBytes.get() == NULL
            || replacementBytes.size() > sizeof(callbackContext->replacementBytes)) {
        maybeThrowIcuException(env, "replacementBytes", U_ILLEGAL_ARGUMENT_ERROR);
        return;
    }
    memcpy(callbackContext->replacementBytes, replacementBytes.get(), replacementBytes.size());
    callbackContext->replacementByteCount = replacementBytes.size();

    UErrorCode errorCode = U_ZERO_ERROR;
    ucnv_setFromUCallBack(cnv, CHARSET_ENCODER_CALLBACK, callbackContext, NULL, NULL, &errorCode);
    // Iff callbackContextDeleter holds a reference to a callbackContext we can
    // prevent it being automatically deleted here as responsibility for deletion
    // has passed to the code that closes the NativeConverter.
    callbackContextDeleter.release();
    maybeThrowIcuException(env, "ucnv_setFromUCallBack", errorCode);
}

#endif
static void decoderIgnoreCallback(const void*, UConverterToUnicodeArgs*, const char*, int32_t, UConverterCallbackReason, UErrorCode* err) {
    // The icu4c UCNV_FROM_U_CALLBACK_SKIP callback requires that the context is NULL, which is
    // never true for us.
    *err = U_ZERO_ERROR;
}

static void decoderReplaceCallback(const void* rawContext,
        UConverterToUnicodeArgs* toArgs, const char*, int32_t, UConverterCallbackReason,
        UErrorCode* err) {
    if (!rawContext) {
        return;
    }
    const DecoderCallbackContext* context = reinterpret_cast<const DecoderCallbackContext*>(rawContext);
    *err = U_ZERO_ERROR;
    ucnv_cbToUWriteUChars(toArgs,context->replacementChars, context->replacementCharCount, 0, err);
}

static UConverterToUCallback getToUCallback(int32_t mode) {
    switch (mode) {
    case NativeConverter_IGNORE: return decoderIgnoreCallback;
    case NativeConverter_REPLACE: return decoderReplaceCallback;
    case NativeConverter_REPORT: return UCNV_TO_U_CALLBACK_STOP;
    }
    abort();
}

static void CHARSET_DECODER_CALLBACK(const void* rawContext, UConverterToUnicodeArgs* args,
        const char* codeUnits, int32_t length,
        UConverterCallbackReason reason, UErrorCode* status) {
    if (!rawContext) {
        return;
    }
    const DecoderCallbackContext* ctx = reinterpret_cast<const DecoderCallbackContext*>(rawContext);
    switch(reason) {
    case UCNV_UNASSIGNED:
        ctx->onUnmappableInput(ctx, args, codeUnits, length, reason, status);
        return;
    case UCNV_ILLEGAL:
    case UCNV_IRREGULAR:
        ctx->onMalformedInput(ctx, args, codeUnits, length, reason, status);
        return;
    case UCNV_CLOSE:
        delete ctx;
        return;
    default:
        *status = U_ILLEGAL_ARGUMENT_ERROR;
        return;
    }
}

#if !defined(NATIVE_CHARSET_CONVERTER)
static void NativeConverter_setCallbackDecode(JNIEnv* env, jclass, jlong address,
        jint onMalformedInput, jint onUnmappableInput, jstring javaReplacement) {
    UConverter* cnv = toUConverter(address);
    if (cnv == NULL) {
        maybeThrowIcuException(env, "toConverter", U_ILLEGAL_ARGUMENT_ERROR);
        return;
    }

    UConverterToUCallback oldCallback;
    const void* oldCallbackContext;
    ucnv_getToUCallBack(cnv, &oldCallback, &oldCallbackContext);

    DecoderCallbackContext* callbackContext = const_cast<DecoderCallbackContext*>(
            reinterpret_cast<const DecoderCallbackContext*>(oldCallbackContext));
    // Hold the reference to any new callbackContext we create in a unique_ptr
    // so that the default behavior is to collect it automatically if we exit
    // early.
    std::unique_ptr<DecoderCallbackContext> callbackContextDeleter;
    if (callbackContext == NULL) {
        callbackContext = new DecoderCallbackContext;
        callbackContextDeleter.reset(callbackContext);
    }

    callbackContext->onMalformedInput = getToUCallback(onMalformedInput);
    callbackContext->onUnmappableInput = getToUCallback(onUnmappableInput);

    ScopedStringChars replacement(env, javaReplacement);
    if (replacement.get() == NULL
                || replacement.size() > sizeof(callbackContext->replacementChars) / sizeof(UChar)) {
        maybeThrowIcuException(env, "replacement", U_ILLEGAL_ARGUMENT_ERROR);
        return;
    }
    u_strncpy(callbackContext->replacementChars, reinterpret_cast<const UChar*>(replacement.get()), replacement.size());
    callbackContext->replacementCharCount = replacement.size();

    UErrorCode errorCode = U_ZERO_ERROR;
    ucnv_setToUCallBack(cnv, CHARSET_DECODER_CALLBACK, callbackContext, NULL, NULL, &errorCode);
    // Iff callbackContextDeleter holds a reference to a callbackContext we can
    // prevent it being automatically deleted here as responsibility for deletion
    // has passed to the code that closes the NativeConverter.
    callbackContextDeleter.release();
    maybeThrowIcuException(env, "ucnv_setToUCallBack", errorCode);
}

static jfloat NativeConverter_getAveCharsPerByte(JNIEnv* env, jclass, jlong handle) {
    return (1 / (jfloat) NativeConverter_getMaxBytesPerChar(env, NULL, handle));
}

static jbyteArray NativeConverter_getSubstitutionBytes(JNIEnv* env, jclass, jlong address) {
    UConverter* cnv = toUConverter(address);
    if (cnv == NULL) {
        return NULL;
    }
    UErrorCode status = U_ZERO_ERROR;
    char replacementBytes[MAX_REPLACEMENT_LENGTH];
    int8_t len = sizeof(replacementBytes);
    ucnv_getSubstChars(cnv, replacementBytes, &len, &status);
    if (!U_SUCCESS(status)) {
        return env->NewByteArray(0);
    }
    jbyteArray result = env->NewByteArray(len);
    if (result == NULL) {
        return NULL;
    }
    env->SetByteArrayRegion(result, 0, len, reinterpret_cast<jbyte*>(replacementBytes));
    return result;
}

static jboolean NativeConverter_contains(JNIEnv* env, jclass, jstring name1, jstring name2) {
    ScopedUtfChars name1Chars(env, name1);
    if (name1Chars.c_str() == NULL) {
        return JNI_FALSE;
    }
    ScopedUtfChars name2Chars(env, name2);
    if (name2Chars.c_str() == NULL) {
        return JNI_FALSE;
    }

    UErrorCode errorCode = U_ZERO_ERROR;
    icu::LocalUConverterPointer converter1(ucnv_open(name1Chars.c_str(), &errorCode));
    icu::UnicodeSet set1;
    ucnv_getUnicodeSet(&*converter1, set1.toUSet(), UCNV_ROUNDTRIP_SET, &errorCode);

    icu::LocalUConverterPointer converter2(ucnv_open(name2Chars.c_str(), &errorCode));
    icu::UnicodeSet set2;
    ucnv_getUnicodeSet(&*converter2, set2.toUSet(), UCNV_ROUNDTRIP_SET, &errorCode);

    return U_SUCCESS(errorCode) && set1.containsAll(set2);
}

static jobject NativeConverter_charsetForName(JNIEnv* env, jclass, jstring charsetName) {
    ScopedUtfChars charsetNameChars(env, charsetName);
    if (charsetNameChars.c_str() == NULL) {
        return NULL;
    }

    // Get ICU's canonical name for this charset.
    const char* icuCanonicalName = getICUCanonicalName(charsetNameChars.c_str());
    if (icuCanonicalName == NULL) {
        return NULL;
    }

    // Get Java's canonical name for this charset.
    jstring javaCanonicalName = getJavaCanonicalName(env, icuCanonicalName);
    if (env->ExceptionCheck()) {
        return NULL;
    }

    // Check that this charset is supported.
    {
        // ICU doesn't offer any "isSupported", so we just open and immediately close.
        UErrorCode error = U_ZERO_ERROR;
        icu::LocalUConverterPointer cnv(ucnv_open(icuCanonicalName, &error));
        if (!U_SUCCESS(error)) {
            return NULL;
        }
    }

    // Get the aliases for this charset.
    std::vector<std::string> aliases;
    if (!collectStandardNames(env, icuCanonicalName, "IANA", aliases)) {
        return NULL;
    }
    if (!collectStandardNames(env, icuCanonicalName, "MIME", aliases)) {
        return NULL;
    }
    if (!collectStandardNames(env, icuCanonicalName, "JAVA", aliases)) {
        return NULL;
    }
    if (!collectStandardNames(env, icuCanonicalName, "WINDOWS", aliases)) {
        return NULL;
    }

    jobjectArray javaAliases =
        env->NewObjectArray(aliases.size(), JniConstants::GetStringClass(env), NULL);
    if (javaAliases == NULL) {
        return NULL;
    }
    for (size_t i = 0; i < aliases.size(); ++i) {
        ScopedLocalRef<jstring> s(env, env->NewStringUTF(aliases[i].c_str()));
        if (env->ExceptionCheck()) {
            return NULL;
        }
        env->SetObjectArrayElement(javaAliases, i, s.get());
        if (env->ExceptionCheck()) {
            return NULL;
        }
    }

    // Construct the CharsetICU object.
    static jmethodID charsetConstructor = env->GetMethodID(JniConstants::GetCharsetICUClass(env), "<init>",
            "(Ljava/lang/String;Ljava/lang/String;[Ljava/lang/String;)V");
    if (env->ExceptionCheck()) {
        return NULL;
    }

    char const * versionedIcuCanonicalName = getVersionedIcuCanonicalName(icuCanonicalName);
    jstring versionedIcuCanonicalNameStr = env->NewStringUTF(versionedIcuCanonicalName);
    if (env->ExceptionCheck()) {
        return NULL;
    }

    return env->NewObject(JniConstants::GetCharsetICUClass(env), charsetConstructor,
            javaCanonicalName, versionedIcuCanonicalNameStr, javaAliases);
}

static void FreeNativeConverter(void *converter) {
    ucnv_close(reinterpret_cast<UConverter*>(converter));
}

static jlong NativeConverter_getNativeFinalizer(JNIEnv*, jclass) {
    return reinterpret_cast<jlong>(&FreeNativeConverter);
}

static JNINativeMethod gMethods[] = {
    NATIVE_METHOD(NativeConverter, charsetForName, "(Ljava/lang/String;)Ljava/nio/charset/Charset;"),
    NATIVE_METHOD(NativeConverter, closeConverter, "(J)V"),
    NATIVE_METHOD(NativeConverter, contains, "(Ljava/lang/String;Ljava/lang/String;)Z"),
    NATIVE_METHOD(NativeConverter, decode, "(J[BI[CI[IZ)I"),
    NATIVE_METHOD(NativeConverter, encode, "(J[CI[BI[IZ)I"),
    NATIVE_METHOD(NativeConverter, getAvailableCharsetNames, "()[Ljava/lang/String;"),
    NATIVE_METHOD(NativeConverter, getAveBytesPerChar, "(J)F"),
    NATIVE_METHOD(NativeConverter, getAveCharsPerByte, "(J)F"),
    NATIVE_METHOD(NativeConverter, getMaxBytesPerChar, "(J)I"),
    NATIVE_METHOD(NativeConverter, getSubstitutionBytes, "(J)[B"),
    NATIVE_METHOD(NativeConverter, openConverter, "(Ljava/lang/String;)J"),
    NATIVE_METHOD(NativeConverter, resetByteToChar, "(J)V"),
    NATIVE_METHOD(NativeConverter, resetCharToByte, "(J)V"),
    NATIVE_METHOD(NativeConverter, setCallbackDecode, "(JIILjava/lang/String;)V"),
    NATIVE_METHOD(NativeConverter, setCallbackEncode, "(JII[B)V"),
    NATIVE_METHOD(NativeConverter, getNativeFinalizer, "()J"),
};
void register_com_android_icu_util_charset_NativeConverter(JNIEnv* env) {
    jniRegisterNativeMethods(env, "com/android/icu/charset/NativeConverter", gMethods, NELEM(gMethods));
}

#else
// Original NativeConverter.charsetForName metadata production. The callback receives
// canonical name (0), aliases (1), then versioned ICU name (2), matching original
// construction order. Strings are borrowed only for the callback. No cache lives here.
// Return: 0 unsupported; 1 complete; -1 original ICU enumeration error;
// -2 caller allocation failure. failure preserves ICU code and operation stage.
extern "C" int32_t native_charset_converter_lookup(const char* name,
        bool (*receive)(void*, int32_t, const char*, size_t), void* context,
        CharsetNameFailure* failure) {
    *failure = {};
    const char* canonical = getICUCanonicalName(name);
    if (canonical == nullptr) return 0;
    const std::string javaName = getJavaCanonicalNameValue(canonical);
    if (!receive(context, 0, javaName.data(), javaName.size())) return -2;
    {
        UErrorCode error = U_ZERO_ERROR;
        icu::LocalUConverterPointer cnv(ucnv_open(canonical, &error));
        if (!U_SUCCESS(error)) return 0;
    }
    std::vector<std::string> aliases;
    for (const char* standard : {"IANA", "MIME", "JAVA", "WINDOWS"}) {
        if (!collectStandardNamesValue(canonical, standard, aliases, failure)) return -1;
    }
    for (const std::string& alias : aliases) {
        if (!receive(context, 1, alias.data(), alias.size())) return -2;
    }
    const char* versioned = getVersionedIcuCanonicalName(canonical);
    if (!receive(context, 2, versioned, strlen(versioned))) return -2;
    return 1;
}
// Converter operations below take the already selected ICU-canonical name. Public
// Charset.forName caching/providers remain in libcore, not in this NativeConverter peer.
// Encoder-only replacement of maybeThrowIcuException. The exception declaration is
// selected here by the original IcuUtilities.cpp switch, not inferred from an ICU
// integer or a diagnostic by a Rust consumer. Both strings have static ICU/code lifetime.
// CharsetEncoderICU NativeConverter.openConverter replacement; original ICU peer
// and IcuUtilities declaration/operation stay in this C++ owner.
// ABI-INTEROP: NativeConverter_openConverter, maybeThrowIcuException, ucnv_open
extern "C" void* native_charset_converter_encoder_open(const char* name,
        CharsetEncoderFailure* failure) {
    *failure = {};
    if (name == nullptr) {
        encoderFailure("openConverter", U_ILLEGAL_ARGUMENT_ERROR, failure);
        return nullptr;
    }
    UErrorCode status = U_ZERO_ERROR;
    UConverter* cnv = ucnv_open(name, &status);
    encoderFailure("ucnv_open", status, failure);
    if (U_FAILURE(status)) {
        if (cnv != nullptr) ucnv_close(cnv);
        return nullptr;
    }
    if (cnv == nullptr) encoderFailure("openConverter", U_ILLEGAL_ARGUMENT_ERROR, failure);
    return cnv;
}
extern "C" void* native_charset_converter_open(const char* name, int32_t* error) {
    UErrorCode status = U_ZERO_ERROR;
    UConverter* cnv = ucnv_open(name, &status);
    *error = status;
    if (U_FAILURE(status)) { if (cnv != nullptr) ucnv_close(cnv); return nullptr; }
    if (cnv == nullptr) { *error = U_ILLEGAL_ARGUMENT_ERROR; return nullptr; }
    return cnv;
}
extern "C" void native_charset_converter_close(void* converter) {
    ucnv_close(static_cast<UConverter*>(converter));
}
extern "C" int32_t native_charset_converter_replacement(void* converter, char* bytes) {
    int8_t size = MAX_REPLACEMENT_LENGTH;
    UErrorCode status = U_ZERO_ERROR;
    ucnv_getSubstChars(static_cast<UConverter*>(converter), bytes, &size, &status);
    return U_FAILURE(status) ? -status : size;
}
extern "C" int32_t native_charset_converter_configure_encode(void* converter, const char* bytes,
        size_t size, bool report, CharsetEncoderFailure* failure) {
    *failure = {};
    if (converter == nullptr) {
        encoderFailure("toUConverter", U_ILLEGAL_ARGUMENT_ERROR, failure);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    if (bytes == nullptr || size > MAX_REPLACEMENT_LENGTH) {
        encoderFailure("replacementBytes", U_ILLEGAL_ARGUMENT_ERROR, failure);
        return U_ILLEGAL_ARGUMENT_ERROR;
    }
    UConverter* cnv = static_cast<UConverter*>(converter);
    // Called once per new encoder after its default replacement has been selected.
    auto ctx = std::make_unique<EncoderCallbackContext>();
    ctx->onMalformedInput = getFromUCallback(report ? NativeConverter_REPORT : NativeConverter_REPLACE);
    ctx->onUnmappableInput = getFromUCallback(report ? NativeConverter_REPORT : NativeConverter_REPLACE);
    memcpy(ctx->replacementBytes, bytes, size);
    ctx->replacementByteCount = size;
    UErrorCode status = U_ZERO_ERROR;
    ucnv_setFromUCallBack(cnv, CHARSET_ENCODER_CALLBACK, ctx.get(), nullptr, nullptr, &status);
    if (U_SUCCESS(status)) ctx.release();
    encoderFailure("ucnv_setFromUCallBack", status, failure);
    return status;
}
extern "C" int32_t native_charset_converter_max_char_bytes(void* converter) {
    return ucnv_getMaxCharSize(static_cast<UConverter*>(converter));
}
extern "C" float native_charset_converter_average_char_bytes(void* converter) {
    UConverter* cnv = static_cast<UConverter*>(converter);
    return (ucnv_getMaxCharSize(cnv) + ucnv_getMinCharSize(cnv)) / 2.0;
}
extern "C" float native_charset_converter_average_byte_chars(void* converter) {
    return 1 / static_cast<float>(native_charset_converter_max_char_bytes(converter));
}
extern "C" int32_t native_charset_converter_encode(void* converter, const uint16_t* source,
        int32_t sourceEnd, char* target, int32_t targetEnd, int32_t* data, bool flush,
        CharsetEncoderFailure* failure) {
    const auto status = encodeChars(static_cast<UConverter*>(converter),
            reinterpret_cast<const UChar*>(source), sourceEnd, target, targetEnd, data, flush);
    // Same shouldCodecThrow gates as the original NativeConverter.encode JNI path.
    const bool managedResult = flush
            ? status == U_BUFFER_OVERFLOW_ERROR || status == U_TRUNCATED_CHAR_FOUND
            : status == U_BUFFER_OVERFLOW_ERROR || status == U_INVALID_CHAR_FOUND
                    || status == U_ILLEGAL_CHAR_FOUND;
    *failure = {};
    if (!managedResult) encoderFailure("ucnv_fromUnicode", status, failure);
    return status;
}
extern "C" void native_charset_converter_reset(void* converter) {
    ucnv_resetFromUnicode(static_cast<UConverter*>(converter));
}
extern "C" int32_t native_charset_converter_configure_decode_report(void* converter, bool report) {
    auto ctx = std::make_unique<DecoderCallbackContext>();
    ctx->onMalformedInput = getToUCallback(report ? NativeConverter_REPORT : NativeConverter_REPLACE);
    ctx->onUnmappableInput = getToUCallback(report ? NativeConverter_REPORT : NativeConverter_REPLACE);
    ctx->replacementChars[0] = 0xfffd;
    ctx->replacementCharCount = 1;
    UErrorCode status = U_ZERO_ERROR;
    ucnv_setToUCallBack(static_cast<UConverter*>(converter), CHARSET_DECODER_CALLBACK,
            ctx.get(), nullptr, nullptr, &status);
    if (U_SUCCESS(status)) ctx.release();
    return status;
}
// ABI-INTEROP: NativeConverter_setCallbackDecode, maybeThrowIcuException, ucnv_setToUCallBack
// Same callback context and its original replacement fields. Existing REPORT/REPLACE
// constructors above retain their default U+FFFD; only this requested instance is changed.
extern "C" void native_charset_converter_configure_decode(void* converter,
        bool malformedReport, bool unmappableReport, const uint16_t* replacement,
        size_t length, CharsetEncoderFailure* failure) {
    UConverter* cnv = static_cast<UConverter*>(converter);
    *failure = {};
    if (cnv == nullptr) {
        encoderFailure("toConverter", U_ILLEGAL_ARGUMENT_ERROR, failure);
        return;
    }
    UConverterToUCallback oldCallback;
    const void* oldContext;
    ucnv_getToUCallBack(cnv, &oldCallback, &oldContext);
    auto* context = const_cast<DecoderCallbackContext*>(
            reinterpret_cast<const DecoderCallbackContext*>(oldContext));
    std::unique_ptr<DecoderCallbackContext> owned;
    if (context == nullptr) {
        owned = std::make_unique<DecoderCallbackContext>();
        context = owned.get();
    }
    context->onMalformedInput = getToUCallback(malformedReport ? NativeConverter_REPORT : NativeConverter_REPLACE);
    context->onUnmappableInput = getToUCallback(unmappableReport ? NativeConverter_REPORT : NativeConverter_REPLACE);
    if (replacement == nullptr || length > MAX_REPLACEMENT_LENGTH) {
        encoderFailure("replacement", U_ILLEGAL_ARGUMENT_ERROR, failure);
        return;
    }
    u_strncpy(context->replacementChars, reinterpret_cast<const UChar*>(replacement), length);
    context->replacementCharCount = length;
    UErrorCode status = U_ZERO_ERROR;
    ucnv_setToUCallBack(cnv, CHARSET_DECODER_CALLBACK, context, nullptr, nullptr, &status);
    // Same release ordering as the original setCallbackDecode, including its error path.
    owned.release();
    encoderFailure("ucnv_setToUCallBack", status, failure);
}
// ABI-INTEROP: NativeConverter_decode, maybeThrowIcuException
extern "C" void native_charset_converter_decode_failure(int32_t status,
        CharsetEncoderFailure* failure) {
    encoderFailure("ucnv_toUnicode", static_cast<UErrorCode>(status), failure);
}
extern "C" int32_t native_charset_converter_decode(void* converter, const char* source,
        int32_t sourceEnd, uint16_t* target, int32_t targetEnd, int32_t* data, bool flush) {
    return decodeBytes(static_cast<UConverter*>(converter), source, sourceEnd,
            reinterpret_cast<UChar*>(target), targetEnd, data, flush);
}
extern "C" void native_charset_converter_reset_decode(void* converter) {
    ucnv_resetToUnicode(static_cast<UConverter*>(converter));
}
#endif
