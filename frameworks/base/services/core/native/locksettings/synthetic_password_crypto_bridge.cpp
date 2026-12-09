// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// AOSP SyntheticPasswordCrypto's SHA-512, SP800-108 and AES-256-GCM operations,
// using the platform BoringSSL shared engine rather than another crypto owner.
#include <openssl/evp.h>
#include <openssl/hmac.h>
#include <openssl/mem.h>
#include <openssl/rand.h>
#include <openssl/sha.h>
#include <android/hidl/manager/1.2/IServiceManager.h>
#include <hidl/HidlTransportSupport.h>
#include <array>
#include <climits>
#include <cstddef>
#include <cstdint>
#include <vector>

namespace {
constexpr size_t kPersonalizationLength = 128;
constexpr size_t kSha512Length = 64;
constexpr size_t kAesKeyLength = 32;
constexpr size_t kGcmIvLength = 12;
constexpr size_t kGcmTagLength = 16;
}

extern "C" bool native_lss_personalized_hash(const uint8_t* personalization,
        size_t personalization_length, const uint8_t* data, size_t data_length,
        uint8_t* result) {
    if (personalization_length > kPersonalizationLength) return false;
    SHA512_CTX sha;
    std::array<uint8_t, kPersonalizationLength> padded {};
    for (size_t i = 0; i < personalization_length; ++i) padded[i] = personalization[i];
    if (SHA512_Init(&sha) != 1 ||
        SHA512_Update(&sha, padded.data(), padded.size()) != 1 ||
        SHA512_Update(&sha, data, data_length) != 1 ||
        SHA512_Final(result, &sha) != 1) {
        OPENSSL_cleanse(&sha, sizeof(sha));
        OPENSSL_cleanse(padded.data(), padded.size());
        return false;
    }
    OPENSSL_cleanse(&sha, sizeof(sha));
    OPENSSL_cleanse(padded.data(), padded.size());
    return true;
}

extern "C" bool native_lss_sp800_derive(const uint8_t* key, size_t key_length,
        const uint8_t* label, size_t label_length, const uint8_t* context,
        size_t context_length, uint8_t* result) {
    // SP800Derive.withContext: counter=1 || label || 0 || context ||
    // BE32(context bits) || BE32(output bits=256).
    if (context_length > UINT32_MAX / 8 || key_length > INT32_MAX) return false;
    std::vector<uint8_t> input;
    input.reserve(4 + label_length + 1 + context_length + 8);
    input.insert(input.end(), {0, 0, 0, 1});
    input.insert(input.end(), label, label + label_length);
    input.push_back(0);
    input.insert(input.end(), context, context + context_length);
    const uint32_t bits = static_cast<uint32_t>(context_length * 8);
    input.insert(input.end(), {static_cast<uint8_t>(bits >> 24), static_cast<uint8_t>(bits >> 16),
        static_cast<uint8_t>(bits >> 8), static_cast<uint8_t>(bits), 0, 0, 1, 0});
    unsigned int length = 0;
    const bool success = HMAC(EVP_sha256(), key, static_cast<int>(key_length),
        input.data(), input.size(), result, &length) != nullptr && length == 32;
    OPENSSL_cleanse(input.data(), input.size());
    return success;
}

extern "C" bool native_lss_decrypt_software_sp_blob(const uint8_t* protector_secret,
        size_t protector_secret_length, const uint8_t* blob, size_t blob_length,
        void* output, void (*receive)(void*, const uint8_t*, size_t)) {
    if (blob_length < kGcmIvLength + kGcmTagLength) return false;
    constexpr uint8_t kApplicationId[] = "application-id";
    std::array<uint8_t, kSha512Length> key_hash {};
    if (!native_lss_personalized_hash(kApplicationId, sizeof(kApplicationId) - 1,
        protector_secret, protector_secret_length, key_hash.data())) return false;
    EVP_AEAD_CTX aead;
    if (!EVP_AEAD_CTX_init(&aead, EVP_aead_aes_256_gcm(), key_hash.data(),
        kAesKeyLength, kGcmTagLength, nullptr)) {
        OPENSSL_cleanse(key_hash.data(), key_hash.size());
        return false;
    }
    const size_t ciphertext_length = blob_length - kGcmIvLength;
    std::vector<uint8_t> plaintext(ciphertext_length);
    size_t plaintext_length = 0;
    const bool success = EVP_AEAD_CTX_open(&aead, plaintext.data(), &plaintext_length,
        plaintext.size(), blob, kGcmIvLength, blob + kGcmIvLength,
        ciphertext_length, nullptr, 0);
    if (success) receive(output, plaintext.data(), plaintext_length);
    OPENSSL_cleanse(plaintext.data(), plaintext.size());
    EVP_AEAD_CTX_cleanup(&aead);
    OPENSSL_cleanse(key_hash.data(), key_hash.size());
    return success;
}

// ABI-INTEROP: RAND_bytes
extern "C" bool native_lss_random_bytes(uint8_t* buffer, size_t length) {
    return RAND_bytes(buffer, length) == 1;
}

// ABI-INTEROP: EVP_PBE_scrypt
extern "C" bool native_lss_scrypt(const uint8_t* password, size_t password_length,
        const uint8_t* salt, size_t salt_length, uint64_t n, uint64_t r, uint64_t p,
        uint8_t* output, size_t output_length) {
    return EVP_PBE_scrypt(reinterpret_cast<const char*>(password), password_length,
        salt, salt_length, n, r, p, 0, output, output_length) == 1;
}

// ABI-INTEROP: android::hardware::defaultServiceManager1_2
extern "C" int32_t native_lss_hidl_weaver_transport() {
    using android::hidl::manager::V1_0::IServiceManager;
    const auto manager = android::hardware::defaultServiceManager1_2();
    if (manager == nullptr) return -1;
    const auto transport = manager->getTransport("android.hardware.weaver@1.0::IWeaver",
                                                  "default");
    if (!transport.isOk()) return -1;
    return static_cast<IServiceManager::Transport>(transport) == IServiceManager::Transport::EMPTY
        ? 0 : 1;
}

// ABI-INTEROP: EVP_AEAD_CTX_seal
extern "C" bool native_lss_aes_gcm_seal(const uint8_t* key, size_t key_length,
        const uint8_t* plaintext, size_t plaintext_length, uint8_t* output,
        size_t output_length) {
    if (key_length < kAesKeyLength || output_length < kGcmIvLength + kGcmTagLength ||
        output_length - kGcmIvLength - kGcmTagLength != plaintext_length) return false;
    if (RAND_bytes(output, kGcmIvLength) != 1) return false;
    EVP_AEAD_CTX cipher;
    if (!EVP_AEAD_CTX_init(&cipher, EVP_aead_aes_256_gcm(), key, kAesKeyLength,
        kGcmTagLength, nullptr)) return false;
    size_t encrypted_length = 0;
    const bool success = EVP_AEAD_CTX_seal(&cipher, output + kGcmIvLength, &encrypted_length,
        output_length - kGcmIvLength, output, kGcmIvLength, plaintext, plaintext_length,
        nullptr, 0) == 1 && encrypted_length == plaintext_length + kGcmTagLength;
    EVP_AEAD_CTX_cleanup(&cipher);
    return success;
}
