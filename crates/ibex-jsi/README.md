# `ibex-jsi`

Prototype React Native JSI (`facebook::jsi::Runtime`) adapter over `ibex-vm`, targeting React Native 0.89+ and Expo SDK 59+ with both CocoaPods and SwiftPM support.

## Architecture

- **`src/` + `include/ibex_jsi.h` (`IbexJSICore`):** Thin Rust `staticlib` exposing a flat C11 ABI over `ibex-vm`. Keeps all Rust code independent of React Native C++ headers and ABI.
- **`cpp/IbexRuntime.{h,cpp}`:** Thin C++ `facebook::jsi::Runtime` subclass delegating to `ibex_jsi.h`, compiled against the consumer app's exact React Native JSI headers.
- **`apple/IbexRuntimeFactory.{h,mm}`:** React Native 0.89 `JSRuntimeFactory` wrapper exposing `jsrt_create_ibex_factory()`, `jsrt_prewarm_ibex_bundle_path()`, and `jsrt_clear_ibex_prewarm_cache()` for `RCTDefaultReactNativeFactoryDelegate` / `ExpoReactNativeFactoryDelegate`.

## Building `IbexJSICore.xcframework`

```sh
./crates/ibex-jsi/scripts/build-xcframework.sh
# Pass --no-compiler to omit ibex-compile when shipping precompiled .ibc bytecode only.
# Pass --with-macos to also include an arm64 macOS slice.
```

## Using in an Expo SDK 59 / React Native 0.89 iOS app

### AppDelegate.swift

```swift
import Expo
import IbexJSI
import React
import ReactAppDependencyProvider

class ReactNativeDelegate: ExpoReactNativeFactoryDelegate {
  override func createJSRuntimeFactory() -> JSRuntimeFactoryRef {
    if let url = bundleURL(), url.isFileURL {
      jsrt_prewarm_ibex_bundle_path(url.path)
    }
    return jsrt_create_ibex_factory()
  }
}
```

### CocoaPods

In your `ios/Podfile`:

```ruby
pod 'IbexJSI', :path => '/path/to/ibex/crates/ibex-jsi'
```

### SwiftPM

Add `crates/ibex-jsi` as a local Swift package (with `apple/Products/IbexJSICore.xcframework` built first) and link the `IbexJSI` product. When resolving directly against a local `react-native` SwiftPM package, set `REACT_NATIVE_PACKAGE_PATH=/path/to/node_modules/react-native`.
