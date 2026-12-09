// Copyright 2026 The Android Open Source Project
// SPDX-License-Identifier: Apache-2.0

package rust

import (
	"strings"

	"github.com/google/blueprint"
	"github.com/google/blueprint/proptools"

	"android/soong/android"
	"android/soong/cc"
)

func init() {
	android.InitRegistrationContext.RegisterSingletonType("rust_runtime_exports", runtimeExportSingletonFactory)
}

var runtimeExportsTool = pctx.SourcePathVariable("runtimeExportsTool", "build/soong/scripts/rust_runtime_exports.py")

var rustRuntimeExports = pctx.AndroidStaticRule("rustRuntimeExports", blueprint.RuleParams{
	Command:        "$runtimeExportsTool --nm ${cc_config.ClangBin}/llvm-nm --readelf ${cc_config.ClangBin}/llvm-readelf --rsp $sourceRsp --out $out --consumers $out.inputs $trimC $exportMap",
	CommandDeps:    []string{"$runtimeExportsTool", "${cc_config.ClangBin}/llvm-nm", "${cc_config.ClangBin}/llvm-readelf"},
	Rspfile:        "$out.inputs",
	RspfileContent: "$consumers",
	Restat:         true,
}, "sourceRsp", "consumers", "trimC", "exportMap")

type runtimeExportLink struct {
	rsp           android.Path
	runtimeRsp    android.WritablePath
	versionScript android.WritablePath
	exportMap     android.Path
	cVersions     android.WritablePath
	output        android.WritablePath
	args          map[string]string
	implicits     android.Paths
	orderOnly     android.Paths
}

// Public compiler metadata continues to describe the complete Rust link view.
// The installed ELF and its matching debug symbols use UnstrippedOutputFile.
func (mod *Module) rustLinkInterface() android.Path {
	if library, ok := mod.compiler.(*libraryDecorator); ok && library.linkInterfaceOutputFile != nil {
		return library.linkInterfaceOutputFile
	}
	return mod.UnstrippedOutputFile()
}

type runtimeExportSingleton struct{}

// A measured symbol order applies only to the matching Native release link.
func nativeAndroidSymbolOrder(ctx android.PathContext, arch android.ArchType, variable string) android.OptionalPath {
	if arch != android.X86_64 || !ctx.Config().VendorConfig("native_android").Bool("enabled") ||
		ctx.Config().Getenv("NATIVE_ANDROID_BUILD_MODE") != "release" {
		return android.OptionalPath{}
	}
	if path := ctx.Config().Getenv(variable); path != "" {
		return android.OptionalPathForPath(android.PathForSource(ctx, path))
	}
	return android.OptionalPath{}
}

func symbolOrderLinkFlag(order android.Path) string {
	return "-Xlinker --symbol-ordering-file -Xlinker " + proptools.ShellEscape(order.String())
}

func runtimeExportSingletonFactory() android.Singleton {
	return &runtimeExportSingleton{}
}

func (s *runtimeExportSingleton) GenerateBuildActions(ctx android.SingletonContext) {
	var producers []*Module
	modulesByName := make(map[string][]android.Module)
	ctx.VisitAllModules(func(mod android.Module) {
		if !mod.Enabled() || mod.Target().Os != android.Android {
			return
		}
		name := ctx.ModuleName(mod)
		if rust, ok := mod.(*Module); ok {
			if library, ok := rust.compiler.(*libraryDecorator); ok && library.runtimeExports != nil {
				producers = append(producers, rust)
			}
			if rust.HiddenFromMake() || rust.hideApexVariantFromMake || rust.PreventInstall() {
				return
			}
			if library, ok := rust.compiler.(libraryInterface); ok && !library.dylib() && !library.shared() {
				return
			}
			name += rust.AndroidMkSuffix()
		} else if native, ok := mod.(*cc.Module); ok {
			if native.HiddenFromMake() || native.Properties.PreventInstall || native.IsStubs() ||
				(native.CcLibraryInterface() && native.Static()) {
				return
			}
			if ctx.ModuleHasProvider(mod, android.ApexInfoProvider) &&
				!ctx.ModuleProvider(mod, android.ApexInfoProvider).(android.ApexInfo).IsForPlatform() {
				return
			}
			name += native.SubName()
		} else if mod.IsHideFromMake() {
			return
		}
		modulesByName[name] = append(modulesByName[name], mod)
	})
	if len(producers) == 0 {
		return
	}
	packages := ctx.Config().RuntimeProductPackages()
	if len(packages) == 0 {
		ctx.Errorf("dylib.trim_runtime_exports requires Runtime_product_packages from the product configuration")
		return
	}
	visited := make(map[android.Module]bool)
	var productModules []android.Module
	var visit func(android.Module)
	visitName := func(name string) {
		// Make permits architecture-qualified package names. Final ELF
		// collection below remains local to the producer's architecture.
		name = strings.TrimSuffix(strings.TrimSuffix(name, ":32"), ":64")
		for _, mod := range modulesByName[name] {
			visit(mod)
		}
	}
	visit = func(mod android.Module) {
		if visited[mod] {
			return
		}
		visited[mod] = true
		switch module := mod.(type) {
		case *Module:
			if executable, ok := module.compiler.(binaryInterface); ok && executable.binary() &&
				(executable.testBinary() || !proptools.BoolDefault(module.Installable(), true)) {
				return
			}
		case *cc.Module:
			if module.TestOnly() {
				return
			}
		}
		productModules = append(productModules, mod)
		ctx.VisitDirectDeps(mod, visit)
		// Make installs required modules even without a link dependency.
		// native_system_server is a phony requiring its dlopen image.
		if mod.Target().Os == android.Android {
			for _, name := range mod.RequiredModuleNames() {
				visitName(name)
			}
			for _, name := range mod.TargetRequiredModuleNames() {
				visitName(name)
			}
		}
	}
	for _, name := range packages {
		visitName(name)
	}
	// C/C++ source cannot generate Rust ABI names by itself. Include native
	// ELFs which embed a Rust static library, and opaque prebuilt ELFs; a Rust
	// shared dependency is collected independently. Do not pull every C++
	// executable/variant into a Framework-only build just to find no _R names.
	rustStatic := make(map[android.Module]bool)
	var containsRustStatic func(android.Module) bool
	containsRustStatic = func(mod android.Module) bool {
		if value, known := rustStatic[mod]; known {
			return value
		}
		rustStatic[mod] = false
		ctx.VisitDirectDeps(mod, func(dep android.Module) {
			switch child := dep.(type) {
			case *Module:
				if library, ok := child.compiler.(libraryInterface); ok && library.static() {
					rustStatic[mod] = true
				}
			case *cc.Module:
				if child.CcLibraryInterface() && child.Static() && containsRustStatic(dep) {
					rustStatic[mod] = true
				}
			}
		})
		return rustStatic[mod]
	}
	for _, producer := range producers {
		library := producer.compiler.(*libraryDecorator)
		plan := library.runtimeExports
		trimRuntimeC := Bool(library.Properties.Dylib.Trim_runtime_c_exports)
		trimC := ""
		if trimRuntimeC {
			trimC = "--trim-c"
		}
		sdkConsumers := make(map[android.Module]bool)
		var linksSdk func(android.Module) bool
		linksSdk = func(mod android.Module) bool {
			if value, known := sdkConsumers[mod]; known {
				return value
			}
			sdkConsumers[mod] = false
			ctx.VisitDirectDeps(mod, func(dep android.Module) {
				native, ok := dep.(*cc.Module)
				if !ok || !native.CcLibraryInterface() {
					return
				}
				if native.Shared() && native.OutputFile().Valid() &&
					native.OutputFile().Path().Base() == plan.output.Base() {
					sdkConsumers[mod] = true
				} else if native.Static() && linksSdk(dep) {
					sdkConsumers[mod] = true
				}
			})
			return sdkConsumers[mod]
		}
		var consumers android.Paths
		for _, mod := range productModules {
			if mod == producer || mod.Target().Os != producer.Target().Os ||
				mod.Target().Arch.ArchType != producer.Target().Arch.ArchType {
				continue
			}
			var elf android.Path
			switch dep := mod.(type) {
			case *Module:
				if library, ok := dep.compiler.(libraryInterface); ok && !library.dylib() && !library.shared() {
					continue
				}
				elf = dep.rustLinkInterface()
				if library, ok := dep.compiler.(*libraryDecorator); ok && trimRuntimeC && library.runtimeExports != nil &&
					!Bool(library.Properties.Dylib.Trim_runtime_c_exports) {
					// Rust-only runtime links use full interfaces, so this edge is
					// acyclic and excludes imports from discarded consumer sections.
					elf = library.runtimeExports.output
				}
				if binary, ok := dep.compiler.(binaryInterface); ok && binary.binary() {
					// Use the executable installed by the product.
					if output := dep.OutputFile(); output.Valid() {
						elf = output.Path()
					}
				}
			case cc.LinkableInterface:
				// Stubs describe a link boundary; they are never a loaded
				// consumer. Their inherited static deps can still mention
				// Rust, so containsRustStatic alone cannot identify them.
				if native, ok := mod.(*cc.Module); ok && native.IsStubs() {
					continue
				}
				if !dep.IsPrebuilt() && !containsRustStatic(mod) &&
					(!trimRuntimeC || !linksSdk(mod)) {
					continue
				}
				elf = dep.UnstrippedOutputFile()
			}
			if elf != nil && !strings.HasSuffix(elf.String(), ".a") && !strings.HasSuffix(elf.String(), ".o") {
				consumers = append(consumers, elf)
			}
		}
		consumers = android.SortedUniquePaths(consumers)
		rsp := plan.runtimeRsp
		versionScript := plan.versionScript
		inputs := append(android.Paths{plan.rsp}, consumers...)
		maps := android.WritablePaths{versionScript}
		var exportMap string
		if plan.exportMap != nil {
			inputs = append(inputs, plan.exportMap)
			maps = append(maps, plan.cVersions)
			exportMap = "--extra-map " + proptools.ShellEscape(plan.exportMap.String())
		}
		ctx.Build(pctx, android.BuildParams{
			Rule:            rustRuntimeExports,
			Description:     "Rust runtime exports " + producer.Name(),
			Output:          rsp,
			ImplicitOutputs: maps,
			Inputs:          inputs,
			Args: map[string]string{
				"sourceRsp": plan.rsp.String(),
				"consumers": strings.Join(proptools.ShellEscapeList(consumers.Strings()), " "),
				"trimC":     trimC,
				"exportMap": exportMap,
			},
		})
		// Localization alone does not remove code generated for the full Rust
		// interface. Collect unreachable sections only in the installed view;
		// the compiler-facing link and its metadata must remain complete.
		runtimeArgs := make(map[string]string, len(plan.args))
		for key, value := range plan.args {
			runtimeArgs[key] = value
		}
		runtimeArgs["linkFlags"] += " -Wl,--gc-sections"
		linkInputs := append(append(append(maps.Paths(), plan.rsp), plan.implicits...), library.linkInterfaceOutputFile)
		if producer.Name() == "libnative_framework" &&
			ctx.Config().VendorConfig("native_android").Bool("enabled") &&
			ctx.Config().Getenv("NATIVE_ANDROID_BUILD_MODE") != "debug" {
			// Group LLVM's cold and startup input sections in the installed image.
			runtimeArgs["linkFlags"] += " -Wl,-z,keep-text-section-prefix"
			if order := nativeAndroidSymbolOrder(ctx, producer.Target().Arch.ArchType, "NATIVE_ANDROID_FRAMEWORK_SYMBOL_ORDER"); order.Valid() {
				runtimeArgs["linkFlags"] += " " + symbolOrderLinkFlag(order.Path())
				linkInputs = append(linkInputs, order.Path())
			}
		}
		ctx.Build(pctx, android.BuildParams{
			Rule:        rustLink,
			Description: "Rust runtime link " + producer.Name(),
			Output:      plan.output,
			Input:       rsp,
			Implicits:   linkInputs,
			OrderOnly:   plan.orderOnly,
			Args:        runtimeArgs,
		})
	}
}
