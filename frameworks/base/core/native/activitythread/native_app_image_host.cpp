// SPDX-FileCopyrightText: 2026 wffy@hotmail.com (Native Android contributions)
// SPDX-License-Identifier: Apache-2.0

#include <android/binder_libbinder.h>
#include <android/dlext.h>
#include <dlfcn.h>
#include <elf.h>
#include <fcntl.h>
#include <limits.h>
#include <link.h>
#include <native_activitythread/native_app_image_host.h>
#include <nativeloader/native_image_pages.h>
#include <nativeloader/native_loader.h>
#include <sys/stat.h>
#include <sys/statvfs.h>
#include <unistd.h>
#include <utils/String8.h>

#include <atomic>
#include <cerrno>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <cstring>
#include <new>
#include <string>
#include <type_traits>
#include <vector>

// Directly linked original Framework Application SDK operation; never resolved by name.
// The host checks this linked SDK constructor's code provenance without calling it.
extern "C" void native_application_new(void* field_issue, void* application);

namespace {

constexpr uint32_t kAndroidUserRange = 100000;
constexpr size_t kMaxPackageName = 255;
constexpr size_t kMaxIsaName = 63;
constexpr size_t kMaxComponentName = 4096;

void SetError(char* buffer, size_t size, const char* message) {
    if (buffer == nullptr || size == 0) return;
    std::snprintf(buffer, size, "%s", message == nullptr ? "unknown error" : message);
}

void SetErrnoError(char* buffer, size_t size, const char* operation) {
    if (buffer == nullptr || size == 0) return;
    std::snprintf(buffer, size, "%s: %s", operation, std::strerror(errno));
}

bool CopyView(NativeAndroidAppImageUtf8ViewV1 view, size_t maximum, bool empty_allowed,
              std::string* value) {
    if (value == nullptr || view.size > maximum || (!empty_allowed && view.size == 0) ||
        (view.size != 0 && view.data == nullptr)) {
        return false;
    }
    if (view.size == 0) {
        value->clear();
        return true;
    }
    value->assign(reinterpret_cast<const char*>(view.data), view.size);
    return value->find('\0') == std::string::npos;
}

bool IsCanonicalAbsolutePath(const std::string& path) {
    if (path.size() < 2 || path[0] != '/' || path.back() == '/' || path.size() >= PATH_MAX) {
        return false;
    }
    size_t component_start = 1;
    while (component_start < path.size()) {
        const size_t component_end = path.find('/', component_start);
        const size_t end = component_end == std::string::npos ? path.size() : component_end;
        const std::string component = path.substr(component_start, end - component_start);
        if (component.empty() || component == "." || component == "..") return false;
        component_start = end + 1;
    }
    return true;
}

bool UnderRoot(const std::string& path, const char* root) {
    const size_t size = std::strlen(root);
    return path.size() > size && path.compare(0, size, root) == 0 && path[size] == '/';
}

bool IsReadOnlySystemImagePath(const std::string& path) {
    return UnderRoot(path, "/system") || UnderRoot(path, "/system_ext") ||
            UnderRoot(path, "/product") || UnderRoot(path, "/vendor") || UnderRoot(path, "/odm") ||
            UnderRoot(path, "/apex");
}

const char* ProcessInstructionSet() {
#if defined(__aarch64__)
    return "arm64";
#elif defined(__arm__)
    return "arm";
#elif defined(__x86_64__)
    return "x86_64";
#elif defined(__i386__)
    return "x86";
#elif defined(__riscv) && __riscv_xlen == 64
    return "riscv64";
#else
    return nullptr;
#endif
}

bool SameFile(const struct stat& left, const struct stat& right) {
    return left.st_dev == right.st_dev && left.st_ino == right.st_ino &&
            left.st_size == right.st_size && left.st_mode == right.st_mode;
}

struct ReadableRangeQuery {
    uintptr_t image_base;
    uintptr_t begin;
    uintptr_t end;
    bool readable;
};

int FindReadableRange(dl_phdr_info* info, size_t, void* opaque) {
    auto* query = static_cast<ReadableRangeQuery*>(opaque);
    if (static_cast<uintptr_t>(info->dlpi_addr) != query->image_base) return 0;
    for (ElfW(Half) index = 0; index < info->dlpi_phnum; ++index) {
        const ElfW(Phdr)& header = info->dlpi_phdr[index];
        if (header.p_type != PT_LOAD || (header.p_flags & PF_R) == 0) continue;
        const uintptr_t begin = static_cast<uintptr_t>(info->dlpi_addr) + header.p_vaddr;
        if (header.p_memsz > UINTPTR_MAX - begin) continue;
        const uintptr_t end = begin + header.p_memsz;
        if (query->begin >= begin && query->end <= end) {
            query->readable = true;
            return 1;
        }
    }
    return 1;
}

bool ReadableInImage(const void* pointer, size_t size, uintptr_t image_base) {
    if (pointer == nullptr || size == 0) return false;
    const uintptr_t begin = reinterpret_cast<uintptr_t>(pointer);
    if (size > UINTPTR_MAX - begin) return false;
    ReadableRangeQuery query{image_base, begin, begin + size, false};
    dl_iterate_phdr(FindReadableRange, &query);
    return query.readable;
}

bool AddressOwnedByImage(const void* address, uintptr_t image_base, const struct stat& image_stat) {
    if (address == nullptr) return false;
    Dl_info info{};
    if (dladdr(address, &info) == 0 || info.dli_fbase == nullptr || info.dli_fname == nullptr ||
        reinterpret_cast<uintptr_t>(info.dli_fbase) != image_base) {
        return false;
    }
    struct stat owner_stat {};
    return stat(info.dli_fname, &owner_stat) == 0 && SameFile(image_stat, owner_stat);
}

// Standard ELF artifact identity, independently of every APP callback.
bool ReadExact(int fd, void* output, size_t size, uint64_t offset, uint64_t file_size) {
    if (offset > file_size || size > file_size - offset) return false;
    auto* bytes = static_cast<uint8_t*>(output);
    size_t done = 0;
    while (done < size) {
        const ssize_t count = pread(fd, bytes + done, size - done, offset + done);
        if (count < 0 && errno == EINTR) continue;
        if (count <= 0) return false;
        done += static_cast<size_t>(count);
    }
    return true;
}

bool VerifyElfIdentity(int fd, uint64_t file_size, const uint8_t* expected_id) {
    ElfW(Ehdr) header{};
    if (!ReadExact(fd, &header, sizeof(header), 0, file_size) ||
        std::memcmp(header.e_ident, ELFMAG, SELFMAG) != 0 ||
        header.e_ident[EI_CLASS] != (sizeof(void*) == 8 ? ELFCLASS64 : ELFCLASS32) ||
        header.e_ident[EI_DATA] != ELFDATA2LSB || header.e_ident[EI_VERSION] != EV_CURRENT ||
        header.e_version != EV_CURRENT || header.e_type != ET_DYN ||
        header.e_ehsize != sizeof(header) || header.e_phentsize != sizeof(ElfW(Phdr)) ||
        header.e_phnum == 0 || header.e_phnum > 1024) return false;
#if defined(__x86_64__)
    constexpr uint16_t machine = EM_X86_64;
#elif defined(__i386__)
    constexpr uint16_t machine = EM_386;
#elif defined(__aarch64__)
    constexpr uint16_t machine = EM_AARCH64;
#elif defined(__arm__)
    constexpr uint16_t machine = EM_ARM;
#else
    return false;
#endif
    if (header.e_machine != machine) return false;
    std::vector<ElfW(Phdr)> headers(header.e_phnum);
    if (!ReadExact(fd, headers.data(), headers.size() * sizeof(headers[0]),
                   header.e_phoff, file_size)) return false;
    bool found = false;
    for (const auto& ph : headers) {
        if (ph.p_type != PT_NOTE) continue;
        // This bounds parsing storage, not the image size or unrelated program segments.
        if (ph.p_filesz > 1024 * 1024) return false;
        std::vector<uint8_t> notes(ph.p_filesz);
        if (!ReadExact(fd, notes.data(), notes.size(), ph.p_offset, file_size)) return false;
        size_t offset = 0;
        while (offset < notes.size()) {
            if (notes.size() - offset < sizeof(ElfW(Nhdr))) return false;
            ElfW(Nhdr) note{};
            std::memcpy(&note, notes.data() + offset, sizeof(note));
            offset += sizeof(note);
            const uint64_t name_size = (static_cast<uint64_t>(note.n_namesz) + 3) & ~UINT64_C(3);
            const uint64_t data_size = (static_cast<uint64_t>(note.n_descsz) + 3) & ~UINT64_C(3);
            if (name_size > notes.size() - offset ||
                data_size > notes.size() - offset - name_size) return false;
            const auto* name = notes.data() + offset;
            const auto* data = name + name_size;
            if (note.n_type == NT_GNU_BUILD_ID && note.n_namesz == 4 &&
                std::memcmp(name, "GNU", 4) == 0) {
                if (found || note.n_descsz != NATIVE_ANDROID_APP_IMAGE_ID_SIZE_V2 ||
                    std::memcmp(data, expected_id, NATIVE_ANDROID_APP_IMAGE_ID_SIZE_V2) != 0)
                    return false;
                found = true;
            }
            offset += name_size + data_size;
        }
    }
    // A build-id is the supplied artifact identity, not a signature or a content digest proof.
    return found;
}

struct ImageConstructors {
    NativeAndroidInstantiateApplicationV2 instantiate_application = nullptr;
    NativeAndroidInstantiateServiceV2 instantiate_service = nullptr;
    NativeAndroidInstantiateReceiverV2 instantiate_receiver = nullptr;
    NativeAndroidInstantiateProviderV2 instantiate_provider = nullptr;
    NativeAndroidInstantiateBackupAgentV2 instantiate_backup_agent = nullptr;
    NativeAndroidInstantiateActivityV2 instantiate_activity = nullptr;
};

bool IsZeroed(const NativeAndroidAppImageComponentV2& component) {
    const NativeAndroidAppImageComponentV2 zero{};
    return std::memcmp(&component, &zero, sizeof(component)) == 0;
}

} // namespace

struct NativeAndroidAppImageHost {
    std::atomic<uint32_t> references{1};
    // Like NativeActivity, keep executable code once APP execution can publish
    // callbacks or errors. This does not retain the host, fd or component data.
    // Validation-only loads still unload normally. Set before the constructor:
    // a failing constructor may already have published an original exception.
    std::atomic<bool> code_entered{false};
    int image_fd = -1;
    void* linker_handle = nullptr;
    bool native_bridge = false;
    uintptr_t image_base = 0;
    struct stat image_stat {};
    ImageConstructors constructors;
};

namespace {

void CloseImage(void* handle, bool bridge) {
    char* error = nullptr;
    android::CloseNativeLibrary(handle, bridge, &error);
    android::NativeLoaderFreeErrorMessage(error);
}

void DestroyHost(NativeAndroidAppImageHost* host) {
    if (host->linker_handle != nullptr && !host->code_entered.load(std::memory_order_relaxed)) {
        CloseImage(host->linker_handle, host->native_bridge);
    }
    if (host->image_fd >= 0) close(host->image_fd);
    delete host;
}

void ReleaseHost(NativeAndroidAppImageHost* host) {
    if (host != nullptr && host->references.fetch_sub(1, std::memory_order_acq_rel) == 1) {
        DestroyHost(host);
    }
}

enum class ComponentRole { Other, Application, Receiver };

// A base lease is issued by the linked Framework SDK. Code ownership is
// checked here; Rust admits the original typed lease by its class identity.
bool IsFrameworkReferenceOperation(const void* address) {
    if (address == nullptr) return false;
    const void* anchor = reinterpret_cast<const void*>(&native_application_new);
    Dl_info owner{};
    if (dladdr(anchor, &owner) == 0 || owner.dli_fname == nullptr ||
        owner.dli_fbase == nullptr) return false;
    char canonical[PATH_MAX];
    if (realpath(owner.dli_fname, canonical) == nullptr) return false;
    const std::string path(canonical);
    const char* framework_path = sizeof(void*) == 8
            ? "/system/lib64/libnative_framework.dylib.so"
            : "/system/lib/libnative_framework.dylib.so";
    if (path != framework_path ||
        !IsCanonicalAbsolutePath(path) || !IsReadOnlySystemImagePath(path)) return false;
    const int fd = open(canonical, O_RDONLY | O_CLOEXEC | O_NOFOLLOW);
    if (fd < 0) return false;
    struct stat opened {}, loaded {};
    struct statvfs filesystem {};
    const bool safe = fstat(fd, &opened) == 0 && stat(owner.dli_fname, &loaded) == 0 &&
            SameFile(opened, loaded) && S_ISREG(opened.st_mode) && opened.st_uid == 0 &&
            (opened.st_mode & (S_IWGRP | S_IWOTH)) == 0 && fstatvfs(fd, &filesystem) == 0 &&
            (filesystem.f_flag & ST_RDONLY) != 0 &&
            AddressOwnedByImage(anchor, reinterpret_cast<uintptr_t>(owner.dli_fbase), opened) &&
            ReadableInImage(anchor, 1, reinterpret_cast<uintptr_t>(owner.dli_fbase)) &&
            AddressOwnedByImage(address, reinterpret_cast<uintptr_t>(owner.dli_fbase), opened) &&
            ReadableInImage(address, 1, reinterpret_cast<uintptr_t>(owner.dli_fbase));
    close(fd);
    return safe;
}

bool HasFrameworkReference(const NativeAndroidAppImageObjectReferenceV2& lease) {
    return lease.data != nullptr &&
            IsFrameworkReferenceOperation(reinterpret_cast<const void*>(lease.retain)) &&
            IsFrameworkReferenceOperation(reinterpret_cast<const void*>(lease.release));
}

bool IsEmptyReference(const NativeAndroidAppImageObjectReferenceV2& lease) {
    return lease.data == nullptr && lease.retain == nullptr && lease.release == nullptr &&
            lease.class_identity == 0;
}

bool HasComponentDomain(NativeAndroidAppImageHost* host,
                        const NativeAndroidAppImageComponentV2& component, uint64_t domain) {
    struct OperationsPrefix { uint32_t size; uint32_t reserved; uint64_t domain; };
    if (component.interface_struct_size < sizeof(OperationsPrefix) ||
        !ReadableInImage(component.operations, component.interface_struct_size, host->image_base))
        return false;
    const auto* operations = static_cast<const OperationsPrefix*>(component.operations);
    return operations->size == component.interface_struct_size && operations->reserved == 0 &&
            operations->domain == domain;
}

bool ValidateComponent(NativeAndroidAppImageHost* host,
                       const NativeAndroidAppImageComponentV2& component) {
    const bool application = HasComponentDomain(host, component,
            NATIVE_ANDROID_APP_IMAGE_APPLICATION_DOMAIN_V3);
    const bool stateless_receiver = component.instance == nullptr &&
            component.destroy_instance == nullptr && HasComponentDomain(host, component,
            NATIVE_ANDROID_APP_IMAGE_RECEIVER_DOMAIN_V2);
    const bool instance = component.instance != nullptr && component.destroy_instance != nullptr &&
            AddressOwnedByImage(reinterpret_cast<const void*>(component.destroy_instance),
                                host->image_base, host->image_stat);
    return component.struct_size == sizeof(NativeAndroidAppImageComponentV2) &&
            component.interface_abi_version != 0 && component.interface_struct_size != 0 &&
            component.reserved == 0 && (instance || stateless_receiver) &&
            (application || IsEmptyReference(component.application_base)) && component.operations != nullptr &&
            ReadableInImage(component.operations, component.interface_struct_size,
                            host->image_base);
}

void DestroyRejectedComponent(NativeAndroidAppImageHost* host,
                              NativeAndroidAppImageComponentV2* component, ComponentRole role) {
    if (component->instance != nullptr && component->destroy_instance != nullptr &&
        AddressOwnedByImage(reinterpret_cast<const void*>(component->destroy_instance),
                            host->image_base, host->image_stat)) {
        component->destroy_instance(component->instance);
    }
    auto& base = component->application_base;
    if (role == ComponentRole::Application && base.data != nullptr &&
        IsFrameworkReferenceOperation(reinterpret_cast<const void*>(base.release))) {
        base.release(base.data);
    }
    *component = {};
}

void DestroyRejectedActivity(NativeAndroidAppImageHost* host,
                             NativeAndroidAppImageActivityFactoryResultV2* result) {
    // Keep host/image rooted across BOTH foreign callbacks, including partial output.
    // These are distinct owned leases; destroying the derived component does not consume
    // the constructor's separately retained original Activity base.
    DestroyRejectedComponent(host, &result->component, ComponentRole::Other);
    if (result->base.data != nullptr && result->base.release != nullptr) {
        const void* release = reinterpret_cast<const void*>(result->base.release);
        if (IsFrameworkReferenceOperation(release) ||
            AddressOwnedByImage(release, host->image_base, host->image_stat)) {
            result->base.release(result->base.data);
        }
    }
    *result = {};
}

bool ValidateActivity(NativeAndroidAppImageHost* host,
                      const NativeAndroidAppImageActivityFactoryResultV2& result) {
    const auto& component = result.component;
    if (result.struct_size != sizeof(result) || result.base_present != 1 ||
        !HasFrameworkReference(result.base) ||
        result.actual_class_name == nullptr || result.actual_class_name_length == 0 ||
        result.actual_class_name_length > kMaxComponentName ||
        reinterpret_cast<uintptr_t>(result.actual_class_name) % alignof(uint16_t) != 0 ||
        reinterpret_cast<uintptr_t>(result.actual_class_name) >
                UINTPTR_MAX - result.actual_class_name_length * sizeof(uint16_t) ||
        !ReadableInImage(result.actual_class_name,
                         result.actual_class_name_length * sizeof(uint16_t), host->image_base) ||
        (component.interface_abi_version != NATIVE_ANDROID_APP_IMAGE_ACTIVITY_INTERFACE_ABI_V6 &&
         component.interface_abi_version != NATIVE_ANDROID_APP_IMAGE_ACTIVITY_INTERFACE_ABI_V7) ||
        component.interface_struct_size != sizeof(NativeAndroidAppImageActivityOperationsV4) ||
        !ValidateComponent(host, component) ||
        !HasComponentDomain(host, component, NATIVE_ANDROID_APP_IMAGE_ACTIVITY_DOMAIN_V2)) {
        return false;
    }
    const auto* operations =
            static_cast<const NativeAndroidAppImageActivityOperationsV4*>(component.operations);
    const void* callbacks[] = {
            reinterpret_cast<const void*>(operations->dispatch),
            reinterpret_cast<const void*>(operations->on_configuration_changed),
            reinterpret_cast<const void*>(operations->on_picture_in_picture_mode_changed),
            reinterpret_cast<const void*>(operations->on_multi_window_mode_changed),
            reinterpret_cast<const void*>(operations->on_apply_theme_resource),
            reinterpret_cast<const void*>(operations->on_window_attributes_changed),
            reinterpret_cast<const void*>(operations->on_create_view),
            reinterpret_cast<const void*>(operations->object_to_string),
            reinterpret_cast<const void*>(operations->get_theme),
            reinterpret_cast<const void*>(operations->get_resources),
            reinterpret_cast<const void*>(operations->on_create_view_legacy),
            reinterpret_cast<const void*>(operations->attach_base_context),
            reinterpret_cast<const void*>(operations->on_title_changed),
            reinterpret_cast<const void*>(operations->on_top_resumed_activity_changed),
            reinterpret_cast<const void*>(operations->is_finishing),
            reinterpret_cast<const void*>(operations->is_destroyed),
            reinterpret_cast<const void*>(operations->on_content_changed),
            reinterpret_cast<const void*>(operations->get_window_manager),
            reinterpret_cast<const void*>(operations->get_base_context),
            reinterpret_cast<const void*>(operations->on_create_description),
            reinterpret_cast<const void*>(operations->get_window),
            reinterpret_cast<const void*>(operations->on_window_focus_changed),
            reinterpret_cast<const void*>(operations->panel_content),
            reinterpret_cast<const void*>(operations->options_menu),
            reinterpret_cast<const void*>(operations->options_item),
            reinterpret_cast<const void*>(operations->on_navigate_up),
            reinterpret_cast<const void*>(operations->action_mode_started),
            reinterpret_cast<const void*>(operations->action_mode_finished),
            reinterpret_cast<const void*>(operations->create_context_menu),
            reinterpret_cast<const void*>(operations->context_item),
            reinterpret_cast<const void*>(operations->menu_closed),
            reinterpret_cast<const void*>(operations->panel_menu),
            reinterpret_cast<const void*>(operations->dispatch_touch_event),
            reinterpret_cast<const void*>(operations->on_touch_event),
            reinterpret_cast<const void*>(operations->on_user_interaction),
            reinterpret_cast<const void*>(operations->finish),
            reinterpret_cast<const void*>(operations->on_trim_memory),
    };
    for (const void* callback : callbacks) {
        if (!AddressOwnedByImage(callback, host->image_base, host->image_stat)) return false;
    }
    if (operations->create_declared_view != nullptr &&
        !AddressOwnedByImage(reinterpret_cast<const void*>(operations->create_declared_view),
                             host->image_base, host->image_stat)) return false;
    if (operations->create_declared_fragment != nullptr &&
        !AddressOwnedByImage(reinterpret_cast<const void*>(operations->create_declared_fragment),
                             host->image_base, host->image_stat)) return false;
    if (operations->inflation != nullptr &&
        !AddressOwnedByImage(reinterpret_cast<const void*>(operations->inflation),
                             host->image_base, host->image_stat)) return false;
    const void* optional_callbacks[] = {
            reinterpret_cast<const void*>(operations->create_panel_view),
            reinterpret_cast<const void*>(operations->menu.lookup_click),
            reinterpret_cast<const void*>(operations->menu.invoke_click),
            reinterpret_cast<const void*>(operations->menu.construct_view),
            reinterpret_cast<const void*>(operations->menu.construct_provider),
            reinterpret_cast<const void*>(operations->action_mode_starting),
            reinterpret_cast<const void*>(operations->dispatch_key_event),
            reinterpret_cast<const void*>(operations->dispatch_key_shortcut_event),
            reinterpret_cast<const void*>(operations->on_key_shortcut),
            reinterpret_cast<const void*>(operations->on_key_down),
            reinterpret_cast<const void*>(operations->on_key_up),
            reinterpret_cast<const void*>(operations->on_back_pressed),
            reinterpret_cast<const void*>(operations->on_new_intent),
            reinterpret_cast<const void*>(operations->retain_non_configuration_instance),
    };
    for (const void* callback : optional_callbacks) {
        if (callback != nullptr && !AddressOwnedByImage(callback, host->image_base, host->image_stat)) {
            return false;
        }
    }
    if ((operations->menu.lookup_click == nullptr) != (operations->menu.invoke_click == nullptr)) {
        return false;
    }
    return true;
}

template <typename Request, typename Constructor>
int32_t Instantiate(NativeAndroidAppImageHost* host, const Request* request,
                    NativeAndroidAppImageComponentV2* out_component, Constructor constructor,
                    char* error_buffer, size_t error_buffer_size,
                    ComponentRole role = ComponentRole::Other) {
    if (out_component != nullptr) *out_component = {};
    if (host == nullptr || request == nullptr || out_component == nullptr ||
        request->struct_size < sizeof(Request) || request->reserved != 0) {
        SetError(error_buffer, error_buffer_size, "invalid Native app image constructor request");
        return NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2;
    }
    if constexpr (std::is_pointer_v<Constructor>) {
        if (constructor == nullptr) {
            SetError(error_buffer, error_buffer_size,
                     "Native app image does not export this component constructor");
            return NATIVE_ANDROID_APP_IMAGE_COMPONENT_NOT_FOUND_V2;
        }
    }
    NativeAndroidAppImageComponentV2 component{};
    host->code_entered.store(true, std::memory_order_relaxed);
    const int32_t status =
            static_cast<int32_t>(constructor(request, &component));
    if (status != NATIVE_ANDROID_APP_IMAGE_OK_V2) {
        if (!IsZeroed(component)) DestroyRejectedComponent(host, &component, role);
        if (status < NATIVE_ANDROID_APP_IMAGE_INVALID_ARGUMENT_V2 ||
            status > NATIVE_ANDROID_APP_IMAGE_INTERFACE_ABI_MISMATCH_V2) {
            SetError(error_buffer, error_buffer_size,
                     "Native app image constructor returned an invalid status");
            return NATIVE_ANDROID_APP_IMAGE_HOST_DESCRIPTOR_FAILURE_V2;
        }
        SetError(error_buffer, error_buffer_size, "Native app image component construction failed");
        return status;
    }
    const bool role_valid = role == ComponentRole::Application
            ? HasFrameworkReference(component.application_base) && HasComponentDomain(host, component,
                    NATIVE_ANDROID_APP_IMAGE_APPLICATION_DOMAIN_V3)
            : IsEmptyReference(component.application_base) &&
              (component.instance != nullptr || role == ComponentRole::Receiver);
    if (!role_valid || !ValidateComponent(host, component)) {
        DestroyRejectedComponent(host, &component, role);
        SetError(error_buffer, error_buffer_size,
                 "Native app image returned an invalid component interface");
        return NATIVE_ANDROID_APP_IMAGE_HOST_DESCRIPTOR_FAILURE_V2;
    }
    host->references.fetch_add(1, std::memory_order_relaxed);
    *out_component = component;
    return NATIVE_ANDROID_APP_IMAGE_HOST_OK_V2;
}

} // namespace

extern "C" int32_t native_android_app_image_host_load_v2(
        const NativeAndroidAppImageHostLoadRequestV2* request,
        NativeAndroidAppImageHostLoadResultV2* out_result, char* error_buffer,
        size_t error_buffer_size) {
    if (out_result != nullptr) *out_result = {};
    if (request == nullptr || out_result == nullptr ||
        request->struct_size < sizeof(NativeAndroidAppImageHostLoadRequestV2) ||
        request->reserved != 0 || request->package_generation == 0 ||
        request->native_namespace == nullptr ||
        request->user_id != request->uid / kAndroidUserRange) {
        SetError(error_buffer, error_buffer_size, "invalid Native app image load request");
        return NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2;
    }

    std::string package_name;
    std::string selected_isa;
    std::string image_path;
    if (!CopyView(request->package_name, kMaxPackageName, false, &package_name) ||
        !CopyView(request->selected_isa, kMaxIsaName, false, &selected_isa) ||
        !CopyView(request->canonical_image_path, PATH_MAX - 1, false, &image_path)) {
        SetError(error_buffer, error_buffer_size, "invalid Native app image string fact");
        return NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2;
    }
    const char* process_isa = ProcessInstructionSet();
    if (process_isa == nullptr || selected_isa != process_isa) {
        SetError(error_buffer, error_buffer_size,
                 "Native app image ISA does not match this process");
        return NATIVE_ANDROID_APP_IMAGE_HOST_UNSUPPORTED_ISA_V2;
    }
    bool nonzero_image_id = false;
    for (uint8_t byte : request->image_id) nonzero_image_id |= byte != 0;
    if (!nonzero_image_id || !IsCanonicalAbsolutePath(image_path) ||
        !IsReadOnlySystemImagePath(image_path)) {
        SetError(error_buffer, error_buffer_size,
                 "Native app image path or identity is not an accepted system artifact");
        return NATIVE_ANDROID_APP_IMAGE_HOST_PATH_REJECTED_V2;
    }

    const int image_fd = open(image_path.c_str(), O_RDONLY | O_CLOEXEC | O_NOFOLLOW);
    if (image_fd < 0) {
        SetErrnoError(error_buffer, error_buffer_size, "opening Native app image");
        return NATIVE_ANDROID_APP_IMAGE_HOST_FILE_REJECTED_V2;
    }
    struct stat image_stat {};
    struct statvfs image_vfs {};
    char fd_path[64];
    char resolved_path[PATH_MAX];
    std::snprintf(fd_path, sizeof(fd_path), "/proc/self/fd/%d", image_fd);
    const ssize_t resolved_size = readlink(fd_path, resolved_path, sizeof(resolved_path) - 1);
    if (fstat(image_fd, &image_stat) != 0 || fstatvfs(image_fd, &image_vfs) != 0 ||
        resolved_size <= 0 || static_cast<size_t>(resolved_size) >= sizeof(resolved_path)) {
        SetErrnoError(error_buffer, error_buffer_size, "verifying Native app image");
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_FILE_REJECTED_V2;
    }
    resolved_path[resolved_size] = '\0';
    if (!S_ISREG(image_stat.st_mode) || image_stat.st_uid != 0 || image_stat.st_size <= 0 ||
        (image_vfs.f_flag & ST_RDONLY) == 0 || image_path != resolved_path) {
        SetError(error_buffer, error_buffer_size,
                 "Native app image is not the exact read-only root-owned system file");
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_FILE_REJECTED_V2;
    }

    bool native_bridge = false;
    char* loader_error = nullptr;
    void* linker_handle = android::OpenNativeLibraryInNamespaceFromFd(
            static_cast<android::NativeLoaderNamespace*>(request->native_namespace),
            image_path.c_str(), image_fd, &native_bridge, &loader_error);
    if (linker_handle == nullptr) {
        SetError(error_buffer, error_buffer_size, loader_error);
        android::NativeLoaderFreeErrorMessage(loader_error);
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_LINKER_FAILURE_V2;
    }
    android::NativeLoaderFreeErrorMessage(loader_error);
    struct stat image_stat_after {};
    if (fstat(image_fd, &image_stat_after) != 0 || !SameFile(image_stat, image_stat_after)) {
        SetError(error_buffer, error_buffer_size,
                 "Native app image changed while the linker loaded it");
        CloseImage(linker_handle, native_bridge);
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_FILE_REJECTED_V2;
    }

    // Resolve factories from the actual APP module stem. Some existing modules include
    // an "_image" suffix; that suffix is not required by every canonical APP artifact.
    const std::string basename = image_path.substr(image_path.find_last_of('/') + 1);
    const std::string prefix = "libnative_";
    const std::string suffix = ".so";
    if (basename.size() <= prefix.size() + suffix.size() ||
        basename.compare(0, prefix.size(), prefix) != 0 ||
        basename.compare(basename.size() - suffix.size(), suffix.size(), suffix) != 0) {
        SetError(error_buffer, error_buffer_size, "Native image artifact name has no factory owner");
        CloseImage(linker_handle, native_bridge);
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_DESCRIPTOR_FAILURE_V2;
    }
    std::string owner = basename.substr(prefix.size(),
        basename.size() - prefix.size() - suffix.size());
    const std::string image_suffix = "_image";
    if (owner.size() >= image_suffix.size() &&
        owner.compare(owner.size() - image_suffix.size(), image_suffix.size(), image_suffix) == 0) {
        owner.resize(owner.size() - image_suffix.size());
    }
    if (owner.empty()) {
        SetError(error_buffer, error_buffer_size, "Native image artifact name has no factory owner");
        CloseImage(linker_handle, native_bridge);
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_DESCRIPTOR_FAILURE_V2;
    }
    if (!VerifyElfIdentity(image_fd, image_stat.st_size, request->image_id)) {
        SetError(error_buffer, error_buffer_size, "Native image ELF ISA or build-id mismatch");
        CloseImage(linker_handle, native_bridge);
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_DESCRIPTOR_FAILURE_V2;
    }
    ImageConstructors constructors;
    uintptr_t image_base = 0;
    void* symbol = nullptr;
    bool wrong_owner = false;
    const auto resolve = [&](const char* kind) -> void* {
        const std::string name = "native_" + owner + "_instantiate_" + kind;
        dlerror();
        void* address = dlsym(linker_handle, name.c_str());
        if (dlerror() != nullptr || address == nullptr) return nullptr;
        Dl_info info{};
        if (dladdr(address, &info) == 0 || info.dli_fbase == nullptr) {
            wrong_owner = true; return nullptr;
        }
        const auto base = reinterpret_cast<uintptr_t>(info.dli_fbase);
        if ((image_base != 0 && image_base != base) ||
            !AddressOwnedByImage(address, base, image_stat)) {
            wrong_owner = true; return nullptr;
        }
        image_base = base;
        if (symbol == nullptr) symbol = address;
        return address;
    };
    constructors.instantiate_application = reinterpret_cast<NativeAndroidInstantiateApplicationV2>(
        resolve("application_v2"));
    constructors.instantiate_service = reinterpret_cast<NativeAndroidInstantiateServiceV2>(
        resolve("service_v2"));
    constructors.instantiate_receiver = reinterpret_cast<NativeAndroidInstantiateReceiverV2>(
        resolve("receiver_v2"));
    constructors.instantiate_provider = reinterpret_cast<NativeAndroidInstantiateProviderV2>(
        resolve("provider_v2"));
    constructors.instantiate_backup_agent = reinterpret_cast<NativeAndroidInstantiateBackupAgentV2>(
        resolve("backup_agent_v1"));
    constructors.instantiate_activity = reinterpret_cast<NativeAndroidInstantiateActivityV2>(
        resolve("activity_v2"));
    if (wrong_owner || symbol == nullptr) {
        SetError(error_buffer, error_buffer_size, "Native image factory is absent or owned by another ELF");
        CloseImage(linker_handle, native_bridge);
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_SYMBOL_FAILURE_V2;
    }

    if (!native_bridge) {
        android::AdviseNativeImagePages(basename, image_base, false, android::GetReadOnlyImagePages());
    }

    auto* host = new (std::nothrow) NativeAndroidAppImageHost;
    if (host == nullptr) {
        SetError(error_buffer, error_buffer_size, "allocating Native app image host failed");
        CloseImage(linker_handle, native_bridge);
        close(image_fd);
        return NATIVE_ANDROID_APP_IMAGE_HOST_LINKER_FAILURE_V2;
    }
    host->image_fd = image_fd;
    host->linker_handle = linker_handle;
    host->native_bridge = native_bridge;
    host->image_base = image_base;
    host->image_stat = image_stat;
    host->constructors = constructors;
    out_result->struct_size = sizeof(*out_result);
    out_result->descriptor_abi_version = NATIVE_ANDROID_APP_IMAGE_ABI_VERSION_V2;
    out_result->host = host;
    out_result->entry_symbol_identity = reinterpret_cast<uintptr_t>(symbol);
    return NATIVE_ANDROID_APP_IMAGE_HOST_OK_V2;
}

extern "C" void native_android_app_image_host_release_v2(NativeAndroidAppImageHost* host) {
    ReleaseHost(host);
}

// ABI-INTEROP: android::OpenNativeLibrary
// Rust loans the result of the original namespace loader, with its same host retained.
extern "C" void* native_android_app_image_host_library_v2(NativeAndroidAppImageHost* host) {
    return host == nullptr ? nullptr : host->linker_handle;
}

// ABI-INTEROP: android::CloseNativeLibrary
// Rust's owner-specific constructor participates in the original host's close/residency gate.
extern "C" void native_android_app_image_host_mark_code_entered_v2(NativeAndroidAppImageHost* host) {
    if (host != nullptr) host->code_entered.store(true, std::memory_order_relaxed);
}

namespace {

template <typename Constructor>
int32_t InstantiateLifecycle(NativeAndroidAppImageHost* host,
                             const NativeAndroidAppImageFactoryRequestV2* request,
                             NativeAndroidAppImageComponentV2* out_component,
                             Constructor constructor, bool empty_class_allowed,
                             bool host_capability_allowed, bool host_capability_required,
                             const char* component_kind, char* error_buffer,
                             size_t error_buffer_size) {
    std::string class_name;
    if (request == nullptr || request->struct_size != sizeof(*request) || request->reserved != 0 ||
        request->original_failure == nullptr ||
        request->payload_size > NATIVE_ANDROID_APP_IMAGE_DOMAIN_MAX_PAYLOAD_SIZE_V1 ||
        (request->payload_size != 0 && request->payload == nullptr) ||
        !CopyView(request->class_name, kMaxComponentName, empty_class_allowed, &class_name) ||
        ((request->host_context == nullptr) != (request->host_dispatch == nullptr)) ||
        (host_capability_required && request->host_context == nullptr) ||
        (!host_capability_allowed && request->host_context != nullptr)) {
        if (out_component != nullptr) *out_component = {};
        char message[128];
        std::snprintf(message, sizeof(message), "invalid Native %s factory request",
                      component_kind);
        SetError(error_buffer, error_buffer_size, message);
        return NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2;
    }
    // The caller owns this slot. No callback is invoked until the entire
    // same-cohort request is validated; rejected component retirement remains
    // inside Instantiate while this host's loaded image is still alive.
    *request->original_failure = nullptr;
    const ComponentRole role = std::strcmp(component_kind, "Application") == 0
            ? ComponentRole::Application : std::strcmp(component_kind, "BroadcastReceiver") == 0
            ? ComponentRole::Receiver : ComponentRole::Other;
    if (constructor == nullptr) {
        return Instantiate(host, request, out_component, constructor, error_buffer,
                           error_buffer_size, role);
    }
    return Instantiate(host, request, out_component,
            [constructor](const NativeAndroidAppImageFactoryRequestV2* input,
                          NativeAndroidAppImageComponentV2* component) {
                const auto status = constructor(input, component);
                // A non-null failure and a successful component cannot both be
                // accepted. The generic rejection path destroys all component
                // leases, and Rust retires the invalid failure before this host
                // can be released. There is no status-only success fallback.
                return *input->original_failure != nullptr && status !=
                        NATIVE_ANDROID_APP_IMAGE_CONSTRUCTION_FAILED_V2
                        ? NATIVE_ANDROID_APP_IMAGE_INVALID_ARGUMENT_V2 : status;
            }, error_buffer, error_buffer_size, role);
}

} // namespace

extern "C" int32_t native_android_app_image_host_instantiate_application_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size) {
    return InstantiateLifecycle(host, request, out_component,
                                host == nullptr ? nullptr
                                                : host->constructors.instantiate_application,
                                true, true, false, "Application", error_buffer, error_buffer_size);
}

extern "C" int32_t native_android_app_image_host_instantiate_service_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size) {
    return InstantiateLifecycle(host, request, out_component,
                                host == nullptr ? nullptr : host->constructors.instantiate_service,
                                false, true, true, "Service", error_buffer, error_buffer_size);
}

extern "C" int32_t native_android_app_image_host_instantiate_receiver_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageFactoryRequestV2* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size) {
    return InstantiateLifecycle(host, request, out_component,
                                host == nullptr ? nullptr : host->constructors.instantiate_receiver,
                                false, false, false, "BroadcastReceiver", error_buffer,
                                error_buffer_size);
}

extern "C" int32_t native_android_app_image_host_instantiate_activity_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageActivityFactoryRequestV2* request,
        NativeAndroidAppImageActivityFactoryResultV2* out_result, void** out_failure, char* error_buffer,
        size_t error_buffer_size) {
    if (out_result != nullptr) *out_result = {};
    if (out_failure != nullptr) *out_failure = nullptr;
    std::string class_name;
    if (host == nullptr || request == nullptr || out_result == nullptr || out_failure == nullptr ||
        request->struct_size != sizeof(*request) ||
        request->interface_abi_version != NATIVE_ANDROID_APP_IMAGE_ACTIVITY_INTERFACE_ABI_V6 ||
        (request->payload_size != 0 && request->payload == nullptr) ||
        !CopyView(request->class_name, kMaxComponentName, false, &class_name)) {
        SetError(error_buffer, error_buffer_size, "invalid Native Activity constructor request");
        return NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2;
    }
    const auto constructor = host == nullptr ? nullptr : host->constructors.instantiate_activity;
    if (constructor == nullptr) {
        SetError(error_buffer, error_buffer_size,
                 "Native app image does not export its Activity V2 constructor");
        return NATIVE_ANDROID_APP_IMAGE_COMPONENT_NOT_FOUND_V2;
    }
    NativeAndroidAppImageActivityFactoryResultV2 result{};
    result.struct_size = sizeof(result);
    host->code_entered.store(true, std::memory_order_relaxed);
    void* failure = constructor(request, &result);
    if (failure != nullptr) {
        DestroyRejectedActivity(host, &result);
        // Preserve the original owned CF. Executable code is process-resident;
        // the exception still owns its data through readout and final release.
        *out_failure = failure;
        return NATIVE_ANDROID_APP_IMAGE_CONSTRUCTION_FAILED_V2;
    }
    if (!ValidateActivity(host, result)) {
        const size_t actual = result.component.interface_struct_size;
        const size_t expected = sizeof(NativeAndroidAppImageActivityOperationsV4);
        DestroyRejectedActivity(host, &result);
        if (actual != expected) {
            const auto detail = "Native Activity operations size " + std::to_string(actual) +
                                ", expected " + std::to_string(expected);
            SetError(error_buffer, error_buffer_size, detail.c_str());
        } else {
            SetError(error_buffer, error_buffer_size,
                     "Native Activity returned an invalid component/base interface");
        }
        return NATIVE_ANDROID_APP_IMAGE_HOST_DESCRIPTOR_FAILURE_V2;
    }
    host->references.fetch_add(1, std::memory_order_relaxed);
    *out_result = result;
    return NATIVE_ANDROID_APP_IMAGE_HOST_OK_V2;
}

extern "C" int32_t native_android_app_image_host_instantiate_provider_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageProviderRequestV1* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size) {
    std::string class_name;
    std::string split_name;
    if (request == nullptr || request->struct_size < sizeof(*request) || request->reserved != 0 ||
        !CopyView(request->class_name, kMaxComponentName, false, &class_name) ||
        !CopyView(request->split_name, kMaxComponentName, true, &split_name) ||
        request->original_failure == nullptr) {
        if (out_component != nullptr) *out_component = {};
        SetError(error_buffer, error_buffer_size, "invalid Native provider component name");
        return NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2;
    }
    *request->original_failure = nullptr;
    const int32_t status = Instantiate(host, request, out_component,
                       host == nullptr ? nullptr : host->constructors.instantiate_provider,
                       error_buffer, error_buffer_size);
    if (*request->original_failure != nullptr) {
        // Rejected constructor output is released while this actual image is retained.
        // Do not describe/destroy the CF: the resident Rust caller adopts its owned lease.
        if (status == NATIVE_ANDROID_APP_IMAGE_HOST_OK_V2) {
            native_android_app_image_host_component_destroy_v2(host, out_component);
        }
        return NATIVE_ANDROID_APP_IMAGE_CONSTRUCTION_FAILED_V2;
    }
    return status;
}

extern "C" int32_t native_android_app_image_host_instantiate_backup_agent_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageBackupAgentRequestV1* request,
        NativeAndroidAppImageComponentV2* out_component, char* error_buffer,
        size_t error_buffer_size) {
    std::string agent_name;
    if (request == nullptr || request->struct_size < sizeof(*request) || request->reserved != 0 ||
        !CopyView(request->declared_agent_name, kMaxComponentName, true, &agent_name)) {
        if (out_component != nullptr) *out_component = {};
        SetError(error_buffer, error_buffer_size, "invalid Native BackupAgent component name");
        return NATIVE_ANDROID_APP_IMAGE_HOST_INVALID_ARGUMENT_V2;
    }
    return Instantiate(host, request, out_component,
                       host == nullptr ? nullptr : host->constructors.instantiate_backup_agent,
                       error_buffer, error_buffer_size);
}

extern "C" void native_android_app_image_host_component_destroy_v2(
        NativeAndroidAppImageHost* host, NativeAndroidAppImageComponentV2* component) {
    if (host == nullptr || component == nullptr) return;
    if (component->instance != nullptr && component->destroy_instance != nullptr) {
        component->destroy_instance(component->instance);
    }
    const auto& base = component->application_base;
    if (base.data != nullptr) base.release(base.data);
    *component = {};
    ReleaseHost(host);
}

extern "C" uint8_t native_android_app_image_host_component_callback_owned_v2(
        NativeAndroidAppImageHost* host, const NativeAndroidAppImageComponentV2* component,
        const void* callback) {
    return static_cast<uint8_t>(host != nullptr && component != nullptr &&
                                ValidateComponent(host, *component) &&
                                AddressOwnedByImage(callback, host->image_base, host->image_stat));
}

extern "C" uint8_t native_activitythread_binder_matches_descriptor_v1(
        AIBinder* binder, NativeAndroidAppImageUtf8ViewV1 expected_descriptor) {
    if (binder == nullptr || expected_descriptor.data == nullptr || expected_descriptor.size == 0 ||
        expected_descriptor.size > kMaxComponentName) {
        return 0;
    }
    const android::sp<android::IBinder> platform_binder = AIBinder_toPlatformBinder(binder);
    if (platform_binder == nullptr) return 0;
    const android::String8 actual(platform_binder->getInterfaceDescriptor());
    return actual.size() == expected_descriptor.size &&
                    std::memcmp(actual.string(), expected_descriptor.data,
                                expected_descriptor.size) == 0
            ? 1
            : 0;
}
