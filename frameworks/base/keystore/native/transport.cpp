// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

// Original generated Keystore AIDL transport; UTF-16 aliases stay UTF-16 on the Binder wire.
#include <android/binder_libbinder.h>
#include <android/system/keystore2/IKeystoreService.h>
#include <android/system/keystore2/IKeystoreSecurityLevel.h>
#include <android/system/keystore2/KeyEntryResponse.h>
#include <android/system/keystore2/CreateOperationResponse.h>
#include <android/system/keystore2/IKeystoreOperation.h>
#include <android/system/keystore2/KeyDescriptor.h>
#include <android/hardware/security/keymint/KeyParameter.h>
#include <android/hardware/security/keymint/KeyPurpose.h>
#include <android/hardware/security/keymint/Algorithm.h>
#include <android/hardware/security/keymint/SecurityLevel.h>
#include <android/hardware/security/keymint/BlockMode.h>
#include <android/hardware/security/keymint/PaddingMode.h>
#include <utils/String8.h>
#include <string.h>
#include <optional>
#include <utility>
#include <vector>

using android::sp;
using android::system::keystore2::IKeystoreService;
using android::system::keystore2::KeyDescriptor;
using android::system::keystore2::Domain;
namespace km = android::hardware::security::keymint;
namespace ks = android::system::keystore2;
namespace {
using ProxyBegin = bool (*)(const void*, uint32_t);
struct Service {
    sp<IKeystoreService> binder;
    ProxyBegin proxyBegin;
};
}
extern "C" void* native_keystore_transport_create(AIBinder* binder, ProxyBegin proxyBegin) {
    return new Service {
            android::interface_cast<IKeystoreService>(AIBinder_toPlatformBinder(binder)), proxyBegin,
    };
}
extern "C" void native_keystore_transport_destroy(void* service) {
    delete static_cast<Service*>(service);
}
extern "C" void native_keystore_transport_delete(void* service, int32_t ns,
        const uint16_t* alias, size_t length, void* context,
        void (*result)(void*, int32_t, int32_t, int32_t, const uint8_t*, size_t)) {
    KeyDescriptor descriptor;
    descriptor.domain = ns == -1 ? Domain::APP : Domain::SELINUX;
    descriptor.nspace = ns;
    descriptor.alias = android::String16(reinterpret_cast<const char16_t*>(alias), length);
    descriptor.blob = std::nullopt;
    const auto& binder = static_cast<Service*>(service)->binder;
    // Same shared proxy state as ServiceManager/KeyStore2.allowBlocking. This method has no
    // PropagateAllowBlocking reply consumer; do not create a second Parcel/Binder authority.
    static_cast<const Service*>(service)->proxyBegin(android::IInterface::asBinder(binder).get(), 0);
    const auto status = binder->deleteKey(descriptor);
    const auto& message = status.exceptionMessage();
    result(context, status.exceptionCode(), status.transactionError(), status.serviceSpecificErrorCode(),
           reinterpret_cast<const uint8_t*>(message.c_str()), message.size());
}

// ABI-INTEROP: importKey
extern "C" void native_keystore_transport_import_unsecured_sp_key(void* service, int32_t ns,
        const uint16_t* alias, size_t length, const uint8_t* material, size_t material_length,
        bool rollback_resistant, void* context,
        void (*result)(void*, int32_t, int32_t, int32_t, const uint8_t*, size_t)) {
    using Status = android::binder::Status;
    auto emit = [&](const Status& status) {
        const auto& message = status.exceptionMessage();
        result(context, status.exceptionCode(), status.transactionError(),
               status.serviceSpecificErrorCode(),
               reinterpret_cast<const uint8_t*>(message.c_str()), message.size());
    };
    if (material_length != 32) {
        emit(Status::fromExceptionCode(Status::EX_ILLEGAL_ARGUMENT));
        return;
    }
    const auto& binder = static_cast<Service*>(service)->binder;
    static_cast<const Service*>(service)->proxyBegin(android::IInterface::asBinder(binder).get(), 0);
    sp<ks::IKeystoreSecurityLevel> security_level;
    auto status = binder->getSecurityLevel(km::SecurityLevel::TRUSTED_ENVIRONMENT, &security_level);
    if (!status.isOk()) { emit(status); return; }
    if (security_level == nullptr) {
        emit(Status::fromExceptionCode(Status::EX_NULL_POINTER));
        return;
    }

    KeyDescriptor descriptor;
    descriptor.domain = ns == -1 ? Domain::APP : Domain::SELINUX;
    descriptor.nspace = ns;
    descriptor.alias = android::String16(reinterpret_cast<const char16_t*>(alias), length);
    using Value = km::KeyParameterValue;
    std::vector<km::KeyParameter> params;
    auto parameter = [&](km::Tag tag) -> Value& {
        params.emplace_back();
        params.back().tag = tag;
        return params.back().value;
    };
    parameter(km::Tag::ALGORITHM).set<Value::Tag::algorithm>(km::Algorithm::AES);
    parameter(km::Tag::PURPOSE).set<Value::Tag::keyPurpose>(km::KeyPurpose::DECRYPT);
    parameter(km::Tag::MIN_MAC_LENGTH).set<Value::Tag::integer>(96);
    parameter(km::Tag::BLOCK_MODE).set<Value::Tag::blockMode>(km::BlockMode::GCM);
    parameter(km::Tag::PADDING).set<Value::Tag::paddingMode>(km::PaddingMode::NONE);
    parameter(km::Tag::NO_AUTH_REQUIRED).set<Value::Tag::boolValue>(true);
    if (rollback_resistant) {
        parameter(km::Tag::ROLLBACK_RESISTANCE).set<Value::Tag::boolValue>(true);
    }
    // The imported key only authorizes decryption. The corresponding raw key
    // is used briefly for encryption in SyntheticPasswordCrypto and then wiped.
    ks::KeyMetadata metadata;
    std::vector<uint8_t> raw(material, material + material_length);
    status = security_level->importKey(descriptor, std::nullopt, params,
        ks::IKeystoreSecurityLevel::KEY_FLAG_AUTH_BOUND_WITHOUT_CRYPTOGRAPHIC_LSKF_BINDING,
        raw, &metadata);
    memset_explicit(raw.data(), 0, raw.size());
    emit(status);
}

// The original SyntheticPasswordCrypto decrypts its outer AES/GCM layer with the
// namespace-103 AndroidKeyStore key.  Keep that operation on this same KeyStore2 proxy;
// only the byte result and original Binder status cross the narrow owner ABI.
extern "C" void native_keystore_transport_decrypt(void* service, int32_t ns,
        const uint16_t* alias, size_t length, const uint8_t* blob, size_t blob_length,
        void* context, void (*result)(void*, int32_t, int32_t, int32_t,
            const uint8_t*, size_t, const uint8_t*, size_t)) {
    auto emit = [&](const android::binder::Status& status, const std::vector<uint8_t>& bytes) {
        const auto& message = status.exceptionMessage();
        result(context, status.exceptionCode(), status.transactionError(),
            status.serviceSpecificErrorCode(),
            reinterpret_cast<const uint8_t*>(message.c_str()), message.size(),
            bytes.data(), bytes.size());
    };
    if (blob_length < 12 + 16) {
        emit(android::binder::Status::fromExceptionCode(android::binder::Status::EX_ILLEGAL_ARGUMENT), {});
        return;
    }
    KeyDescriptor descriptor;
    descriptor.domain = ns == -1 ? Domain::APP : Domain::SELINUX;
    descriptor.nspace = ns;
    descriptor.alias = android::String16(reinterpret_cast<const char16_t*>(alias), length);
    descriptor.blob = std::nullopt;
    const auto& binder = static_cast<Service*>(service)->binder;
    static_cast<const Service*>(service)->proxyBegin(android::IInterface::asBinder(binder).get(), 0);
    ks::KeyEntryResponse key;
    auto status = binder->getKeyEntry(descriptor, &key);
    if (!status.isOk()) { emit(status, {}); return; }
    using Value = km::KeyParameterValue;
    // Generated V3 KeyParameter is a Parcelable class, not an aggregate. Populate its
    // discriminated value explicitly; initializer-list construction is not valid here.
    std::vector<km::KeyParameter> params;
    km::KeyParameter purpose;
    purpose.tag = km::Tag::PURPOSE;
    purpose.value.set<Value::Tag::keyPurpose>(km::KeyPurpose::DECRYPT);
    params.push_back(std::move(purpose));
    km::KeyParameter mode;
    mode.tag = km::Tag::BLOCK_MODE;
    mode.value.set<Value::Tag::blockMode>(km::BlockMode::GCM);
    params.push_back(std::move(mode));
    km::KeyParameter padding;
    padding.tag = km::Tag::PADDING;
    padding.value.set<Value::Tag::paddingMode>(km::PaddingMode::NONE);
    params.push_back(std::move(padding));
    km::KeyParameter nonce;
    nonce.tag = km::Tag::NONCE;
    nonce.value.set<Value::Tag::blob>(std::vector<uint8_t>(blob, blob + 12));
    params.push_back(std::move(nonce));
    km::KeyParameter mac_length;
    mac_length.tag = km::Tag::MAC_LENGTH;
    mac_length.value.set<Value::Tag::integer>(128);
    params.push_back(std::move(mac_length));
    ks::CreateOperationResponse operation;
    status = key.iSecurityLevel->createOperation(key.metadata.key, params, false, &operation);
    if (!status.isOk()) { emit(status, {}); return; }
    std::optional<std::vector<uint8_t>> plaintext;
    status = operation.iOperation->finish(
        std::vector<uint8_t>(blob + 12, blob + blob_length), std::nullopt, &plaintext);
    if (!status.isOk()) { emit(status, {}); return; }
    emit(status, plaintext.value_or(std::vector<uint8_t>{}));
}
