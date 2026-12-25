# CocoaPods specification for IbexJSI (React Native 0.89+ / Expo SDK 59+)
#
# Run `./scripts/build-xcframework.sh` first to build `apple/Products/IbexJSICore.xcframework`.
# In your Podfile:
#   pod 'IbexJSI', :path => '../path/to/ibex/crates/ibex-jsi'

Pod::Spec.new do |s|
  s.name                  = "IbexJSI"
  s.version               = "0.1.0"
  s.summary               = "React Native JSI (facebook::jsi::Runtime) backed by the Ibex JS/TS VM."
  s.homepage              = "https://ibex.expo.dev/"
  s.license               = { :type => "MIT" }
  s.author                = { "Expo" => "support@expo.dev" }
  s.platforms             = { :ios => "15.1", :osx => "13.0" }
  s.source                = { :path => "." }

  s.source_files          = "cpp/**/*.{h,cpp}", "apple/**/*.{h,mm}"
  s.public_header_files   = "cpp/include/ibex/IbexRuntime.h", "apple/include/IbexRuntimeFactory.h"
  s.header_dir            = "IbexJSI"
  s.module_name           = "IbexJSI"

  s.vendored_frameworks   = "apple/Products/IbexJSICore.xcframework"
  s.libraries             = "c++"

  s.pod_target_xcconfig   = {
    "CLANG_CXX_LANGUAGE_STANDARD" => "c++20",
    "DEFINES_MODULE" => "YES",
    "HEADER_SEARCH_PATHS" => [
      "\"${PODS_TARGET_SRCROOT}/cpp/include\"",
      "\"${PODS_TARGET_SRCROOT}/apple/include\"",
      "\"$(PODS_ROOT)/Headers/Public/React-jsi\"",
      "\"$(PODS_ROOT)/Headers/Public/React-cxxreact\"",
      "\"$(PODS_ROOT)/Headers/Public/React-jsitooling\"",
      "\"$(PODS_ROOT)/Headers/Public/React-RuntimeCore\"",
      "\"$(PODS_ROOT)/Headers/Public/React-jsinspector\"",
      "\"$(PODS_ROOT)/Headers/Public/React-cxxstableapi\"",
    ].join(" "),
  }

  s.dependency "React-jsi"
  s.dependency "React-cxxreact"
  s.dependency "React-jsitooling"
  s.dependency "React-RuntimeCore"
  s.dependency "React-jsinspector"
  s.dependency "React-cxxstableapi"
end
