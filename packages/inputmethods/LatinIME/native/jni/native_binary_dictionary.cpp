/*
 * Copyright (C) 2026 The Android Open Source Project
 * Licensed under the Apache License, Version 2.0 (the "License");
 * you may not use this file except in compliance with the License.
 * You may obtain a copy of the License at
 *     http://www.apache.org/licenses/LICENSE-2.0
 * Unless required by applicable law or agreed to in writing, software
 * distributed under the License is distributed on an "AS IS" BASIS,
 * WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
 * See the License for the specific language governing permissions and
 * limitations under the License.
 */

// Selected BinaryDictionary JNI argument/result conversion only. All policies,
// formats, mmap buffers, suggestions, GC and flush algorithms remain in this
// original libjni_latinime DSO. The caller owns each returned Dictionary handle.
#define LOG_TAG "LatinIME: jni: BinaryDictionary"
#include "native_binary_dictionary.h"

#include <cstring>
#include <vector>

#include "defines.h"
#include "dictionary/header/header_read_write_utils.h"
#include "dictionary/property/unigram_property.h"
#include "dictionary/property/word_property.h"
#include "dictionary/structure/dictionary_structure_with_buffer_policy_factory.h"
#include "suggest/core/dictionary/dictionary.h"
#include "utils/char_utils.h"

namespace {
using latinime::CodePointArrayView;
using latinime::Dictionary;
using latinime::DictionaryHeaderStructurePolicy;
using latinime::DictionaryStructureWithBufferPolicy;
using latinime::DictionaryStructureWithBufferPolicyFactory;
using latinime::HeaderReadWriteUtils;
using latinime::HistoricalInfo;
using latinime::UnigramProperty;
using latinime::WordProperty;
using latinime::NgramProperty;

// NewIntArray originally zero-filled the full original vector length. The
// beginning-of-sentence marker is skipped, leaving trailing zeros rather than
// shrinking the array. Keep JniDataUtils::outputCodePoints' exact filtering.
std::vector<int> headerOutput(const std::vector<int> &input) {
    std::vector<int> output(input.size(), 0);
    size_t position = 0;
    for (const int codePoint : input) {
        int value = codePoint;
        if (!latinime::CharUtils::isInUnicodeSpace(codePoint)) {
            if (codePoint == CODE_POINT_BEGINNING_OF_SENTENCE) continue;
            value = 0xFFFD;
        } else if (codePoint >= 0x01 && codePoint <= 0x1F) {
            value = 0xFFFD;
        }
        output[position++] = value;
    }
    return output;
}

DictionaryStructureWithBufferPolicy::StructurePolicyPtr reopenAfterGc(
        DictionaryStructureWithBufferPolicy::StructurePolicyPtr policy,
        const char *const path) {
    policy->flushWithGC(path);
    // The JNI helper detached this temporary unique_ptr with release(), with
    // no receiving owner. Keep it alive across the original replacement-open
    // order, then retire its mmap/file buffers when this local scope ends.
    return DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
            path, 0 /* offset */, 0 /* size */, true /* isUpdatable */);
}
} // namespace

// ABI-INTEROP: latinime_BinaryDictionary_open
extern "C" void *native_latinime_binary_dictionary_open(const char *path,
        int64_t offset, int64_t length, bool updatable) {
    if (strlen(path) == 0) {
        AKLOGE("DICT: Can't get sourceDir string");
        return nullptr;
    }
    auto policy = DictionaryStructureWithBufferPolicyFactory::newPolicyForExistingDictFile(
            path, static_cast<int>(offset), static_cast<int>(length), updatable);
    if (!policy) return nullptr;
    return new Dictionary(std::move(policy));
}

// ABI-INTEROP: latinime_BinaryDictionary_createOnMemory
extern "C" void *native_latinime_binary_dictionary_create_memory(int64_t format,
        const char *locale, const NativeLatinImeAttribute *attributes, size_t count) {
    std::vector<int> localeCodePoints;
    HeaderReadWriteUtils::insertCharactersIntoVector(locale, &localeCodePoints);
    DictionaryHeaderStructurePolicy::AttributeMap map;
    for (size_t i = 0; i < count; ++i) {
        DictionaryHeaderStructurePolicy::AttributeMap::key_type key;
        HeaderReadWriteUtils::insertCharactersIntoVector(attributes[i].key, &key);
        DictionaryHeaderStructurePolicy::AttributeMap::mapped_type value;
        HeaderReadWriteUtils::insertCharactersIntoVector(attributes[i].value, &value);
        map[key] = value;
    }
    auto policy = DictionaryStructureWithBufferPolicyFactory::newPolicyForOnMemoryDict(
            format, localeCodePoints, &map);
    if (!policy) return nullptr;
    return new Dictionary(std::move(policy));
}

// ABI-INTEROP: Dictionary::logDictionaryInfo
extern "C" void native_latinime_binary_dictionary_info(const void *dictionary,
        char *output, int32_t capacity) {
    static_cast<const Dictionary *>(dictionary)->dictionaryInfo(output, capacity);
}

// ABI-INTEROP: latinime_BinaryDictionary_close
extern "C" void native_latinime_binary_dictionary_close(void *dictionary) {
    delete static_cast<Dictionary *>(dictionary);
}

// ABI-INTEROP: latinime_BinaryDictionary_getFormatVersion
extern "C" int32_t native_latinime_binary_dictionary_format_version(const void *dictionary) {
    if (!dictionary) return 0;
    return static_cast<const Dictionary *>(dictionary)->getDictionaryStructurePolicy()
            ->getHeaderStructurePolicy()->getFormatVersionNumber();
}

// ABI-INTEROP: latinime_BinaryDictionary_getHeaderInfo
extern "C" void native_latinime_binary_dictionary_header_info(const void *dictionary,
        int32_t *size, int32_t *version, void *context, NativeLatinImeHeaderReceiver receiver) {
    if (!dictionary) return;
    const auto *header = static_cast<const Dictionary *>(dictionary)
            ->getDictionaryStructurePolicy()->getHeaderStructurePolicy();
    *size = header->getSize();
    *version = header->getFormatVersionNumber();
    for (const auto &entry : *header->getAttributeMap()) {
        const auto key = headerOutput(entry.first);
        const auto value = headerOutput(entry.second);
        receiver(context, key.data(), key.size(), value.data(), value.size());
    }
}

// ABI-INTEROP: latinime_BinaryDictionary_flush, latinime_BinaryDictionary_flushWithGC
extern "C" bool native_latinime_binary_dictionary_flush(void *dictionary,
        const char *path, bool gc) {
    if (!dictionary) return false;
    auto *value = static_cast<Dictionary *>(dictionary);
    return gc ? value->flushWithGC(path) : value->flush(path);
}

// ABI-INTEROP: latinime_BinaryDictionary_needsToRunGC
extern "C" bool native_latinime_binary_dictionary_needs_gc(void *dictionary,
        bool mindsBlocking) {
    if (!dictionary) return false;
    return static_cast<Dictionary *>(dictionary)->needsToRunGC(mindsBlocking);
}

// ABI-INTEROP: latinime_BinaryDictionary_addUnigramEntry
extern "C" bool native_latinime_binary_dictionary_add_unigram(void *dictionary,
        const int32_t *word, int32_t count, int32_t probability, bool beginning,
        bool notWord, bool offensive, int32_t timestamp) {
    if (!dictionary) return false;
    std::vector<UnigramProperty::ShortcutProperty> shortcuts;
    const UnigramProperty property(beginning, notWord, offensive, probability,
            HistoricalInfo(timestamp, 0 /* level */, 1 /* count */), std::move(shortcuts));
    return static_cast<Dictionary *>(dictionary)->addUnigramEntry(
            CodePointArrayView(word, count), &property);
}

// ABI-INTEROP: latinime_BinaryDictionary_migrateNative
extern "C" bool native_latinime_binary_dictionary_migrate(void *handle,
        const char *path, int64_t format, void *context, NativeLatinImeLogReceiver log) {
    auto *dictionary = static_cast<Dictionary *>(handle);
    if (!dictionary) return false;
    const auto *header = dictionary->getDictionaryStructurePolicy()->getHeaderStructurePolicy();
    auto policy = DictionaryStructureWithBufferPolicyFactory::newPolicyForOnMemoryDict(
            format, *header->getLocale(), header->getAttributeMap());
    if (!policy) {
        log(context, "Cannot migrate header.");
        return false;
    }
    int wordCodePoints[MAX_WORD_LENGTH];
    int wordCodePointCount = 0;
    int token = 0;
    do {
        token = dictionary->getNextWordAndNextToken(token, wordCodePoints, &wordCodePointCount);
        const WordProperty property = dictionary->getWordProperty(
                CodePointArrayView(wordCodePoints, wordCodePointCount));
        if (wordCodePoints[0] == CODE_POINT_BEGINNING_OF_SENTENCE) continue;
        if (policy->needsToRunGC(true /* mindsBlockByGC */)) {
            policy = reopenAfterGc(std::move(policy), path);
            if (!policy) {
                log(context, "Cannot open dict after GC.");
                return false;
            }
        }
        if (!policy->addUnigramEntry(CodePointArrayView(wordCodePoints, wordCodePointCount),
                &property.getUnigramProperty())) {
            log(context, "Cannot add unigram to the new dict.");
            return false;
        }
    } while (token != 0);
    do {
        token = dictionary->getNextWordAndNextToken(token, wordCodePoints, &wordCodePointCount);
        const WordProperty property = dictionary->getWordProperty(
                CodePointArrayView(wordCodePoints, wordCodePointCount));
        if (policy->needsToRunGC(true /* mindsBlockByGC */)) {
            policy = reopenAfterGc(std::move(policy), path);
            if (!policy) {
                log(context, "Cannot open dict after GC.");
                return false;
            }
        }
        for (const NgramProperty &ngram : property.getNgramProperties()) {
            if (!policy->addNgramEntry(&ngram)) {
                log(context, "Cannot add ngram to the new dict.");
                return false;
            }
        }
    } while (token != 0);
    policy->flushWithGC(path);
    return true;
}
