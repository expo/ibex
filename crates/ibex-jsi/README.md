# `ibex-jsi`

Prototype React Native JSI (`facebook::jsi::Runtime`) adapter over `ibex-vm`, targeting React Native 0.89+ and Expo SDK 59+ with Apple (CocoaPods and SwiftPM) and Android (Gradle, CMake, Prefab, fbjni) support.

## Architecture

- **`src/` + `include/ibex_jsi.h` (`IbexJSICore`):** Thin Rust `staticlib` exposing a flat C11 ABI over `ibex-vm`. Keeps all Rust code independent of React Native C++ headers and ABI.
- **`cpp/IbexRuntime.{h,cpp}`:** Thin C++ `facebook::jsi::Runtime` subclass delegating to `ibex_jsi.h`, compiled against the consumer app's exact React Native JSI headers.
- **`apple/IbexRuntimeFactory.{h,mm}`:** React Native 0.89 `JSRuntimeFactory` wrapper exposing `jsrt_create_ibex_factory()`, `jsrt_prewarm_ibex_bundle_path()`, and `jsrt_clear_ibex_prewarm_cache()` for `RCTDefaultReactNativeFactoryDelegate` / `ExpoReactNativeFactoryDelegate`.
- **`android/`:** Gradle Android library module exposing `dev.expo.ibex.jsi.IbexInstance` (`JSRuntimeFactory` subclass backed by fbjni `JIbexInstance`) with `prewarmAsset()`, `prewarmFile()`, and `clearPrewarmCache()`.

## Building `IbexJSICore.xcframework` (Apple)

```sh
./crates/ibex-jsi/scripts/build-xcframework.sh
# Pass --no-compiler to omit ibex-compile when shipping precompiled .ibc bytecode only.
# Pass --with-macos to also include an arm64 macOS slice.
```

## Building `libibex_jsi.a` (Android)

```sh
./crates/ibex-jsi/scripts/build-android.sh
# Pass --no-compiler to omit ibex-compile when shipping precompiled .ibc bytecode only.
# Pass --abis arm64-v8a,x86_64 to target specific ABIs (defaults to all installed Android Rust targets).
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

## Using in an Expo SDK 59 / React Native 0.89 Android app

In `android/settings.gradle`:

```groovy
include(":ibex-jsi")
project(":ibex-jsi").projectDir = new File("/path/to/ibex/crates/ibex-jsi/android")
```

In `android/app/build.gradle`:

```groovy
dependencies {
  implementation(project(":ibex-jsi"))
}
```

In `MainApplication.kt`:

```kotlin
import dev.expo.ibex.jsi.IbexInstance

override val reactHost: ReactHost by lazy {
  ExpoReactHostFactory.getDefaultReactHost(
    context = applicationContext,
    packageList = PackageList(this).packages,
    jsRuntimeFactory = IbexInstance()
  )
}

override fun onCreate() {
  super.onCreate()
  loadReactNative(this)
  // Call after loadReactNative(this) so SoLoader is initialized.
  IbexInstance.prewarmAsset(assets, "index.android.bundle")
  ApplicationLifecycleDispatcher.onApplicationCreate(this)
}
```
