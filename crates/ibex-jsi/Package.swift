// swift-tools-version: 6.0
import Foundation
import PackageDescription

// Run `./scripts/build-xcframework.sh` to produce `apple/Products/IbexJSICore.xcframework`.
//
// When integrating directly with a local React Native 0.89+ SwiftPM package, set:
//   REACT_NATIVE_PACKAGE_PATH=/path/to/node_modules/react-native
// Or, for prebuilt React / Expo SDK 59 SwiftPM graphs, set:
//   REACT_NATIVE_HEADER_SEARCH_PATHS=/path/to/headers1:/path/to/headers2
let reactNativePackagePath = ProcessInfo.processInfo.environment["REACT_NATIVE_PACKAGE_PATH"]
let extraHeaderPaths: [String] = (ProcessInfo.processInfo.environment["REACT_NATIVE_HEADER_SEARCH_PATHS"] ?? "")
  .split(separator: ":")
  .map(String.init)
  .filter { !$0.isEmpty }

var packageDependencies: [Package.Dependency] = []
var jsiTargetDependencies: [Target.Dependency] = ["IbexJSICore"]

if let rnPath = reactNativePackagePath, !rnPath.isEmpty {
  packageDependencies.append(.package(name: "React", path: rnPath))
  jsiTargetDependencies.append(.product(name: "React", package: "React"))
}

var cxxSettings: [CXXSetting] = [
  .headerSearchPath("cpp/include"),
  .headerSearchPath("apple/include"),
]

for headerPath in extraHeaderPaths {
  cxxSettings.append(.unsafeFlags(["-I\(headerPath)"]))
}

let package = Package(
  name: "IbexJSI",
  platforms: [
    .iOS(.v15),
    .macOS(.v13),
  ],
  products: [
    .library(
      name: "IbexJSICore",
      targets: ["IbexJSICore"]
    ),
    .library(
      name: "IbexJSI",
      targets: ["IbexJSI"]
    ),
  ],
  dependencies: packageDependencies,
  targets: [
    .binaryTarget(
      name: "IbexJSICore",
      path: "apple/Products/IbexJSICore.xcframework"
    ),
    .target(
      name: "IbexJSI",
      dependencies: jsiTargetDependencies,
      path: ".",
      exclude: [
        "Cargo.toml",
        "IbexJSI.podspec",
        "README.md",
        "spm.config.json",
        "src",
        "scripts",
        "apple/Products",
      ],
      sources: [
        "cpp/IbexRuntime.cpp",
        "cpp/IbexRuntimeHost.cpp",
        "cpp/IbexRuntimeObjects.cpp",
        "apple/IbexCollator.mm",
        "apple/IbexRuntimeFactory.mm",
      ],
      publicHeadersPath: "apple/include",
      cxxSettings: cxxSettings,
      linkerSettings: [
        .linkedLibrary("c++"),
      ]
    ),
  ],
  cxxLanguageStandard: .cxx20
)
