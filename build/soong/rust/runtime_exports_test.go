// Copyright 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

package rust

import (
	"strings"
	"testing"

	"android/soong/android"
	"android/soong/phony"
)

func TestRuntimeDylibExportBoundary(t *testing.T) {
	result := android.GroupFixturePreparers(
		prepareForRustTest,
		rustMockedFiles.AddToFixture(),
		android.FixtureRegisterWithContext(func(ctx android.RegistrationContext) {
			ctx.RegisterModuleType("phony", phony.PhonyFactory)
		}),
		android.FixtureAddTextFile("runtime.map.txt", "RUNTIME { global: native_entry; local: *; };"),
		android.FixtureModifyProductVariables(func(variables android.FixtureProductVariables) {
			variables.Runtime_product_packages = []string{"runtime_product", "libpurecpp", "libcpp_rust", "libcpp_stub_user", "libsdk_user", "libbinder_sdk_user"}
		}),
	).RunTestWithBp(t, `
		phony {
			name: "runtime_product",
			required: ["libconsumer", "libstaticuser", "device_regression", "device_libtest_regression", "device_cc_regression"],
		}
		rust_library {
			name: "libproducer",
			crate_name: "producer",
			srcs: ["foo.rs"],
			host_supported: true,
			target: { android: { dylib: {
				trim_runtime_exports: true,
				trim_runtime_c_exports: true,
			} } },
		}
		rust_library_dylib {
			name: "libotherproducer",
			crate_name: "otherproducer",
			srcs: ["foo.rs"],
			dylibs: ["libproducer"],
			dylib: { trim_runtime_exports: true },
		}
		rust_library_dylib {
			name: "libstrictpeer",
			crate_name: "strictpeer",
			srcs: ["foo.rs"],
			dylib: { trim_runtime_exports: true, trim_runtime_c_exports: true },
		}
		rust_ffi_shared {
			name: "libstaticuser",
			crate_name: "staticuser",
			srcs: ["foo.rs"],
			rlibs: ["libproducer"],
		}
		rust_ffi_shared {
			name: "libconsumer",
			crate_name: "consumer",
			srcs: ["foo.rs"],
			dylibs: ["libproducer", "libotherproducer", "libstrictpeer"],
			required: ["librequired_image"],
		}
		rust_ffi_shared {
			name: "librequired_image",
			crate_name: "required_image",
			srcs: ["foo.rs"],
			dylibs: ["libproducer"],
		}
		rust_ffi_shared {
			name: "libnot_in_product",
			crate_name: "not_in_product",
			srcs: ["foo.rs"],
			dylibs: ["libproducer"],
		}
		rust_binary {
			name: "device_regression",
			srcs: ["foo.rs"],
			installable: false,
			dylibs: ["libproducer"],
		}
		rust_test {
			name: "device_libtest_regression",
			srcs: ["foo.rs"],
			prefer_rlib: false,
			dylibs: ["libproducer"],
		}
		cc_test {
			name: "device_cc_regression",
			srcs: ["foo.c"],
			gtest: false,
			shared_libs: ["libsdk_link#1"],
		}
		cc_library_shared {
			name: "libpurecpp",
			srcs: ["foo.c"],
		}
		cc_library_shared {
			name: "libsdk_link",
			stem: "libproducer.dylib",
			srcs: ["foo.c"],
			installable: false,
			stubs: { symbol_file: "runtime.map.txt", versions: ["1"] },
		}
		cc_library_shared {
			name: "libsdk_user",
			srcs: ["foo.c"],
			shared_libs: ["libsdk_link#1"],
		}
		cc_library_shared {
			name: "libbinder_link",
			stem: "libproducer.dylib",
			srcs: ["foo.c"],
			installable: false,
			stubs: { symbol_file: "runtime.map.txt", versions: ["1"] },
		}
		cc_library_shared {
			name: "libbinder_sdk_user",
			srcs: ["foo.c"],
			shared_libs: ["libbinder_link#1"],
		}
		rust_ffi_static {
			name: "libembedded",
			crate_name: "embedded",
			srcs: ["foo.rs"],
		}
		cc_library_shared {
			name: "libcpp_rust",
			srcs: ["foo.c"],
			whole_static_libs: ["libembedded"],
			stubs: { symbol_file: "runtime.map.txt", versions: ["1"] },
		}
		cc_library_shared {
			name: "libcpp_stub_user",
			srcs: ["foo.c"],
			whole_static_libs: ["libembedded"],
			shared_libs: ["libcpp_rust#1"],
		}
	`)
	producer := result.ModuleForTests("libproducer", "android_arm64_armv8-a_dylib")
	consumer := result.ModuleForTests("libconsumer", "android_arm64_armv8-a_shared")
	module := producer.Module().(*Module)
	rlib := result.ModuleForTests("libproducer", "android_arm64_armv8-a_rlib_dylib-std").Module().(*Module)
	if rlib.compiler.(*libraryDecorator).runtimeExports != nil || strings.Contains(rlib.rustLinkInterface().String(), "/link-interface/") {
		t.Fatal("dylib trimming must leave the sibling rlib variant unchanged")
	}
	host := result.ModuleForTests("libproducer", "linux_glibc_x86_64_dylib").Module().(*Module)
	if host.compiler.(*libraryDecorator).runtimeExports != nil {
		t.Fatal("device-only trimming must leave the Host variant unchanged")
	}
	if !strings.Contains(module.rustLinkInterface().String(), "/link-interface/") {
		t.Fatal("Rust compiler must retain its complete dylib/metadata view")
	}
	if !strings.Contains(module.UnstrippedOutputFile().String(), "/unstripped/") {
		t.Fatal("debug symbols must refer to the installed runtime link")
	}
	if !strings.Contains(consumer.Rule("rustc").Args["libFlags"], "/link-interface/libproducer.dylib.so") {
		t.Fatal("consumer must compile/link against the complete Rust interface")
	}
	runtime := result.SingletonForTests("rust_runtime_exports").Output(android.PathRelativeToTop(module.UnstrippedOutputFile()))
	if !strings.Contains(runtime.Input.String(), "runtime-exports.rsp") {
		t.Fatal("installed dylib must be built from the runtime export rsp")
	}
	if !strings.Contains(runtime.Args["linkFlags"], "-Wl,--gc-sections") {
		t.Fatal("installed dylib must collect localized unreachable sections")
	}
	if strings.Contains(producer.Rule("rustLink").Args["linkFlags"], "-Wl,--gc-sections") {
		t.Fatal("runtime collection must not change the complete Rust link interface")
	}
	scope := result.SingletonForTests("rust_runtime_exports").Output(runtime.Input.String())
	other := result.ModuleForTests("libotherproducer", "android_arm64_armv8-a_dylib").Module().(*Module)
	if !strings.Contains(scope.Args["consumers"], android.PathRelativeToTop(other.UnstrippedOutputFile())) ||
		strings.Contains(scope.Args["consumers"], android.PathRelativeToTop(other.rustLinkInterface())) {
		t.Fatalf("C export roots must use the runtime link of Rust-only producers: %s", scope.Args["consumers"])
	}
	peer := result.ModuleForTests("libstrictpeer", "android_arm64_armv8-a_dylib").Module().(*Module)
	if !strings.Contains(scope.Args["consumers"], android.PathRelativeToTop(peer.rustLinkInterface())) ||
		strings.Contains(scope.Args["consumers"], android.PathRelativeToTop(peer.UnstrippedOutputFile())) {
		t.Fatalf("producers that trim C exports must use full link interfaces for their peers: %s", scope.Args["consumers"])
	}
	if !strings.Contains(scope.Args["consumers"], "libconsumer") || strings.Contains(scope.Args["consumers"], "libnot_in_product") {
		t.Fatalf("export roots must follow the product graph: %s", scope.Args["consumers"])
	}
	if !strings.Contains(scope.Args["consumers"], "librequired_image") {
		t.Fatal("phony and transitive required dlopen images must be runtime roots")
	}
	if strings.Contains(scope.Args["consumers"], "libpurecpp") || !strings.Contains(scope.Args["consumers"], "libcpp_rust") {
		t.Fatalf("native Rust embedding must be distinguished from pure C++: %s", scope.Args["consumers"])
	}
	if scope.Args["trimC"] != "--trim-c" || !strings.Contains(scope.Args["consumers"], "libsdk_user/") ||
		!strings.Contains(scope.Args["consumers"], "libbinder_sdk_user/") {
		t.Fatalf("C export trimming must include native-only SDK importers: %s", scope.Args["consumers"])
	}
	otherRuntime := result.SingletonForTests("rust_runtime_exports").Output(android.PathRelativeToTop(other.UnstrippedOutputFile()))
	otherScope := result.SingletonForTests("rust_runtime_exports").Output(otherRuntime.Input.String())
	if otherScope.Args["trimC"] != "" || strings.Contains(otherScope.Args["consumers"], "libsdk_user/") {
		t.Fatal("a Rust-only producer retains its original scope")
	}
	if !strings.Contains(otherScope.Args["consumers"], android.PathRelativeToTop(module.rustLinkInterface())) ||
		strings.Contains(otherScope.Args["consumers"], android.PathRelativeToTop(module.UnstrippedOutputFile())) {
		t.Fatalf("Rust-only roots must use the full interface of producers that trim C exports: %s", otherScope.Args["consumers"])
	}
	if strings.Contains(scope.Args["consumers"], "device_libtest_regression") ||
		strings.Contains(scope.Args["consumers"], "device_cc_regression") ||
		strings.Contains(scope.Args["consumers"], "device_regression") {
		t.Fatalf("test binaries and non-installable tools must not root exports: %s", scope.Args["consumers"])
	}
	if strings.Contains(scope.Args["consumers"], "_shared_1/") {
		t.Fatal("link stubs must not become runtime ELF export roots")
	}
	if strings.Contains(scope.Args["consumers"], module.UnstrippedOutputFile().String()) {
		t.Fatal("runtime link must not depend on itself")
	}
}
