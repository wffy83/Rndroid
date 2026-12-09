/*
 * Copyright (C) 2010 The Android Open Source Project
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

#define LOG_TAG "PatternNative"

#include <stdlib.h>
#include "unicode/utypes.h"

static const char* regexDetailMessage(UErrorCode status) {
    // These human-readable error messages were culled from "utypes.h", and then slightly tuned
    // to make more sense in context.
    // If we don't have a special-case, we'll just return the textual name of
    // the enum value (such as U_REGEX_RULE_SYNTAX), which is better than nothing.
    switch (status) {
    case U_REGEX_INTERNAL_ERROR: return "An internal error was detected";
    case U_REGEX_RULE_SYNTAX: return "Syntax error in regexp pattern";
    case U_REGEX_INVALID_STATE: return "Matcher in invalid state for requested operation";
    case U_REGEX_BAD_ESCAPE_SEQUENCE: return "Unrecognized backslash escape sequence in pattern";
    case U_REGEX_PROPERTY_SYNTAX: return "Incorrect Unicode property";
    case U_REGEX_UNIMPLEMENTED: return "Use of unimplemented feature";
    case U_REGEX_MISMATCHED_PAREN: return "Incorrectly nested parentheses in regexp pattern";
    case U_REGEX_NUMBER_TOO_BIG: return "Decimal number is too large";
    case U_REGEX_BAD_INTERVAL: return "Error in {min,max} interval";
    case U_REGEX_MAX_LT_MIN: return "In {min,max}, max is less than min";
    case U_REGEX_INVALID_BACK_REF: return "Back-reference to a non-existent capture group";
    case U_REGEX_INVALID_FLAG: return "Invalid value for match mode flags";
    case U_REGEX_LOOK_BEHIND_LIMIT: return "Look-behind pattern matches must have a bounded maximum length";
    case U_REGEX_SET_CONTAINS_STRING: return "Regular expressions cannot have UnicodeSets containing strings";
    case U_REGEX_OCTAL_TOO_BIG: return "Octal character constants must be <= 0377.";
    case U_REGEX_MISSING_CLOSE_BRACKET: return "Missing closing bracket in character class";
    case U_REGEX_INVALID_RANGE: return "In a character range [x-y], x is greater than y";
    case U_REGEX_STACK_OVERFLOW: return "Regular expression backtrack stack overflow";
    case U_REGEX_TIME_OUT: return "Maximum allowed match time exceeded";
    case U_REGEX_STOPPED_BY_CALLER: return "Matching operation aborted by user callback function";
    default:
        return u_errorName(status);
    }
}

#ifdef NATIVE_REGEX_RUNTIME
#include <memory>
#include "unicode/regex.h"
#include "unicode/utext.h"

// Same ICU owner as PatternNative/MatcherNative. A single synchronous match needs no
// GC-pinned input or persistent Java MatcherState. Pattern remains owned by its caller.
extern "C" void* native_icu_pattern_compile(const char16_t* text, int32_t length,
        uint32_t flags, int32_t* code, int32_t* offset) {
    UErrorCode status = U_ZERO_ERROR;
    UParseError error{};
    error.offset = -1;
    const icu::UnicodeString input(text, length);
    auto* result = icu::RegexPattern::compile(input,
            flags | UREGEX_ERROR_ON_UNKNOWN_ESCAPES, error, status);
    *code = status;
    *offset = error.offset;
    if (U_FAILURE(status)) { delete result; return nullptr; }
    return result;
}

extern "C" void native_icu_pattern_release(void* pattern) {
    delete static_cast<icu::RegexPattern*>(pattern);
}


// ABI-INTEROP: PatternNative_compileImpl, regexDetailMessage, u_errorName
// Borrowed immutable text; the Rust PatternSyntaxException owns desc/pattern/index.
extern "C" const char* native_icu_pattern_failure_text(int32_t code, bool compile) {
    const auto status = static_cast<UErrorCode>(code);
    return compile ? regexDetailMessage(status) : u_errorName(status);
}

// The existing IcuUtilities.maybeThrowIcuException switch's concrete producer fact.
static int32_t runtimeExceptionKind(UErrorCode status) {
    switch (status) {
    case U_ILLEGAL_ARGUMENT_ERROR: return 1;
    case U_INDEX_OUTOFBOUNDS_ERROR:
    case U_BUFFER_OVERFLOW_ERROR: return 2;
    case U_UNSUPPORTED_ERROR: return 3;
    case U_FORMAT_INEXACT_ERROR: return 4;
    default: return 0;
    }
}

// ABI-INTEROP: PatternNative_openMatcherImpl, MatcherNative_setInputImpl, MatcherNative_matchesImpl
// Pattern.matches has no escaped Matcher/groups reader. Preserve constructor ->
// input -> full-match, including the original unchecked post-matches status.
extern "C" int32_t native_icu_pattern_matches(const void* pattern, const char16_t* text,
        int32_t length, int32_t* code, int32_t* failure_stage, int32_t* exception_kind) {
    UErrorCode status = U_ZERO_ERROR;
    std::unique_ptr<icu::RegexMatcher> matcher(
            static_cast<const icu::RegexPattern*>(pattern)->matcher(status));
    if (U_FAILURE(status)) {
        *code = status; *failure_stage = 1; *exception_kind = runtimeExceptionKind(status); return -1;
    }
    UText input = UTEXT_INITIALIZER;
    utext_openUChars(&input, text, length, &status);
    if (U_FAILURE(status)) {
        utext_close(&input);
        *code = status; *failure_stage = 2; *exception_kind = runtimeExceptionKind(status); return -1;
    }
    matcher->reset(&input);
    matcher->region(0, length, status);
    const bool result = matcher->matches(status);
    // The Matcher can reference UText until its destructor.
    matcher.reset();
    utext_close(&input);
    *code = status; *failure_stage = 0; *exception_kind = 0;
    return result ? 1 : 0;
}

// Original MatcherNative peer without Java's GC-pinned String representation.
// The Rust Matcher keeps immutable input live until this peer's destructor returns.
struct NativeMatcherState {
    std::unique_ptr<icu::RegexMatcher> matcher;
    UText input = UTEXT_INITIALIZER;
    UErrorCode status = U_ZERO_ERROR;
    explicit NativeMatcherState(icu::RegexMatcher* value) : matcher(value) {}
    ~NativeMatcherState() { matcher.reset(); utext_close(&input); }
};

// ABI-INTEROP: PatternNative_openMatcherImpl
extern "C" void* native_icu_matcher_create(const void* pattern, int32_t* code, int32_t* kind) {
    UErrorCode status = U_ZERO_ERROR;
    auto* matcher = static_cast<const icu::RegexPattern*>(pattern)->matcher(status);
    *code = status;
    *kind = runtimeExceptionKind(status);
    if (U_FAILURE(status)) { delete matcher; return nullptr; }
    return new NativeMatcherState(matcher);
}

// ABI-INTEROP: MatcherNative_free
extern "C" void native_icu_matcher_release(void* peer) {
    delete static_cast<NativeMatcherState*>(peer);
}

// ABI-INTEROP: MatcherNative_setInputImpl
extern "C" bool native_icu_matcher_set_input(void* peer, const char16_t* text,
        int32_t length, int32_t* code, int32_t* kind) {
    auto* state = static_cast<NativeMatcherState*>(peer);
    // Original MatcherState::updateInput starts a fresh ICU operation on every reset.
    state->status = U_ZERO_ERROR;
    utext_openUChars(&state->input, text, length, &state->status);
    *code = state->status;
    *kind = runtimeExceptionKind(state->status);
    if (U_FAILURE(state->status)) { return false; }
    state->matcher->reset(&state->input);
    state->matcher->region(0, length, state->status);
    state->matcher->useAnchoringBounds(true);
    state->matcher->useTransparentBounds(false);
    // The original region/bounds tail performs no maybeThrowIcuException.
    return true;
}

// ABI-INTEROP: MatcherNative_groupCountImpl
extern "C" int32_t native_icu_matcher_group_count(const void* peer) {
    return static_cast<const NativeMatcherState*>(peer)->matcher->groupCount();
}

// ABI-INTEROP: MatcherNative_matchesImpl
extern "C" bool native_icu_matcher_matches(void* peer, int32_t* offsets) {
    auto* state = static_cast<NativeMatcherState*>(peer);
    const bool matched = state->matcher->matches(state->status);
    if (matched) {
        for (int32_t group = 0; group <= state->matcher->groupCount(); ++group) {
            offsets[2 * group] = state->matcher->start(group, state->status);
            offsets[2 * group + 1] = state->matcher->end(group, state->status);
        }
    }
    // Like the original JNI matchesImpl, post-match ICU status is not translated to a throw.
    return matched;
}

// ABI-INTEROP: MatcherNative_findNextImpl
extern "C" bool native_icu_matcher_find(void* peer, int32_t* offsets) {
    auto* state = static_cast<NativeMatcherState*>(peer);
    const bool matched = state->matcher->find();
    if (matched) {
        for (int32_t group = 0; group <= state->matcher->groupCount(); ++group) {
            offsets[2 * group] = state->matcher->start(group, state->status);
            offsets[2 * group + 1] = state->matcher->end(group, state->status);
        }
    }
    // Original findNextImpl does not translate the post-find status into a throw.
    return matched;
}

// Returns 1 for a full match, 0 for no match, -1 for ICU / buffer errors.
// offsets has two entries per capture, including group zero, in UTF-16 units.
extern "C" int32_t native_icu_pattern_match(const void* pattern, const char16_t* text,
        int32_t length, int32_t* offsets, int32_t capacity, int32_t* code) {
    UErrorCode status = U_ZERO_ERROR;
    UText input = UTEXT_INITIALIZER;
    utext_openUChars(&input, text, length, &status);
    int32_t result = -1;
    {
        std::unique_ptr<icu::RegexMatcher> matcher(
                static_cast<const icu::RegexPattern*>(pattern)->matcher(status));
        if (U_SUCCESS(status)) {
            matcher->reset(&input);
            matcher->region(0, length, status);
            const bool matched = matcher->matches(status);
            // MatcherNative_matchesImpl returns the boolean without translating matcher
            // status into an exception. Keep that distinction from creation/input failures.
            result = matched ? 1 : 0;
            if (matched) {
                if (capacity / 2 <= matcher->groupCount()) {
                    status = U_BUFFER_OVERFLOW_ERROR;
                    result = -1;
                } else {
                    for (int32_t i = 0; i <= matcher->groupCount(); ++i) {
                        offsets[2 * i] = matcher->start(i, status);
                        offsets[2 * i + 1] = matcher->end(i, status);
                    }
                }
            }
        }
    }
    utext_close(&input);
    *code = status;
    return result;
}
#else
#include <nativehelper/JNIHelp.h>
#include <nativehelper/jni_macros.h>

#include "IcuUtilities.h"
#include "MatcherState.h"
#include "unicode/parseerr.h"
#include "unicode/regex.h"

#include "JniConstants.h"
#include "ScopedJavaUnicodeString.h"

// ICU documentation: http://icu-project.org/apiref/icu4c/classRegexPattern.html

static void throwPatternSyntaxException(JNIEnv* env, UErrorCode status, jstring pattern, UParseError error) {
    static jmethodID method = env->GetMethodID(JniConstants::GetPatternSyntaxExceptionClass(env),
            "<init>", "(Ljava/lang/String;Ljava/lang/String;I)V");
    jstring message = env->NewStringUTF(regexDetailMessage(status));
    jclass exceptionClass = JniConstants::GetPatternSyntaxExceptionClass(env);
    jobject exception = env->NewObject(exceptionClass, method, message, pattern, error.offset);
    env->Throw(reinterpret_cast<jthrowable>(exception));
}

static void PatternNative_free(void* addr) {
    delete reinterpret_cast<icu::RegexPattern*>(addr);
}

static jlong PatternNative_getNativeFinalizer(JNIEnv*, jclass) {
    return reinterpret_cast<jlong>(&PatternNative_free);
}

static jlong PatternNative_compileImpl(JNIEnv* env, jclass, jstring javaRegex, jint flags) {
    flags |= UREGEX_ERROR_ON_UNKNOWN_ESCAPES;

    UErrorCode status = U_ZERO_ERROR;
    UParseError error;
    error.offset = -1;

    ScopedJavaUnicodeString regex(env, javaRegex);
    if (!regex.valid()) {
        return 0;
    }
    icu::UnicodeString& regexString(regex.unicodeString());
    icu::RegexPattern* result = icu::RegexPattern::compile(regexString, flags, error, status);
    if (!U_SUCCESS(status)) {
        throwPatternSyntaxException(env, status, javaRegex, error);
    }
    return static_cast<jlong>(reinterpret_cast<uintptr_t>(result));
}

static jlong PatternNative_openMatcherImpl(JNIEnv* env, jclass, jlong addr) {
    icu::RegexPattern* pattern = reinterpret_cast<icu::RegexPattern*>(static_cast<uintptr_t>(addr));
    UErrorCode status = U_ZERO_ERROR;
    icu::RegexMatcher* result = pattern->matcher(status);
    if (maybeThrowIcuException(env, "RegexPattern::matcher", status)) {
        return 0;
    }

    return reinterpret_cast<uintptr_t>(new MatcherState(result));
}

static jint PatternNative_getMatchedGroupIndexImpl(JNIEnv* env, jclass, jlong addr, jstring javaGroupName) {
  icu::RegexPattern* pattern = reinterpret_cast<icu::RegexPattern*>(static_cast<uintptr_t>(addr));
  ScopedJavaUnicodeString groupName(env, javaGroupName);
  UErrorCode status = U_ZERO_ERROR;

  jint result = pattern->groupNumberFromName(groupName.unicodeString(), status);
  if (U_SUCCESS(status)) {
    return result;
  }
  if (status == U_REGEX_INVALID_CAPTURE_GROUP_NAME) {
    return -1;
  }
  maybeThrowIcuException(env, "RegexPattern::groupNumberFromName", status);
  return -1;
}


static JNINativeMethod gMethods[] = {
    NATIVE_METHOD(PatternNative, compileImpl, "(Ljava/lang/String;I)J"),
    NATIVE_METHOD(PatternNative, getNativeFinalizer, "()J"),
    NATIVE_METHOD(PatternNative, openMatcherImpl, "(J)J"),
    NATIVE_METHOD(PatternNative, getMatchedGroupIndexImpl, "(JLjava/lang/String;)I"),
};

void register_com_android_icu_util_regex_PatternNative(JNIEnv* env) {
    jniRegisterNativeMethods(env, "com/android/icu/util/regex/PatternNative", gMethods, NELEM(gMethods));
}
#endif
