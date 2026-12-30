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
# Pass --collator-data to sort strings with ICU4X (+1.2 MB) and not with the platform (LLP 0038 §7).
```

## Building `libibex_jsi.a` (Android)

Supported Android ABIs are `arm64-v8a` and `x86_64`.

```sh
./crates/ibex-jsi/scripts/build-android.sh
# Pass --no-compiler to omit ibex-compile when shipping precompiled .ibc bytecode only.
# Pass --abis arm64-v8a,x86_64 to target specific ABIs (defaults to installed supported targets).
# Pass --collator-data to sort strings with ICU4X (+1.2 MB) and not with the platform (LLP 0038 §7).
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

In `android/gradle.properties`, match `reactNativeArchitectures` to the prebuilt slices (for example `arm64-v8a` for devices or `arm64-v8a,x86_64` when also using x86_64 emulators). Keep `hermesEnabled=true`: libraries such as `react-native-worklets` link against `libhermesvm.so`, and React Native excludes it from the APK when Hermes is disabled; `jsBundleAssetPath` below selects the `.ibc` asset instead of the default Hermes bundle.

```properties
reactNativeArchitectures=arm64-v8a
```

In `android/settings.gradle`:

```groovy
include(":ibex-jsi")
project(":ibex-jsi").projectDir = new File("/path/to/ibex/crates/ibex-jsi/android")
```

In `android/app/build.gradle`, link `:ibex-jsi` and keep `.ibc` bytecode assets uncompressed in the APK so `AAsset_getBuffer` maps them zero-copy:

```groovy
android {
  androidResources {
    noCompress += ["ibc"]
  }
}

dependencies {
  implementation(project(":ibex-jsi"))
}
```

For release builds with precompiled bytecode and prewarming, export the JS bundle and compile it with `ibex3c` into `android/app/src/main/assets/index-ibex.ibc`:

```sh
npx expo export:embed --platform android --dev false --minify false \
  --entry-file index.js --bundle-output /tmp/index.android.js
ibex3c --script --bundle /tmp/index.android.js \
  -o android/app/src/main/assets/index-ibex.ibc
```

In `MainApplication.kt`:

```kotlin
import dev.expo.ibex.jsi.IbexInstance

override val reactHost: ReactHost by lazy {
  ExpoReactHostFactory.getDefaultReactHost(
    context = applicationContext,
    packageList = PackageList(this).packages,
    jsBundleAssetPath = "index-ibex.ibc",
    jsRuntimeFactory = IbexInstance()
  )
}

override fun onCreate() {
  super.onCreate()
  loadReactNative(this)
  // Call after loadReactNative(this) so SoLoader is initialized.
  // Requires an uncompressed IBC0/IBXB asset (see androidResources.noCompress above).
  IbexInstance.prewarmAsset(assets, "index-ibex.ibc")
  ApplicationLifecycleDispatcher.onApplicationCreate(this)
}
```

Note: `ExpoReactHostFactory` consults host handlers before falling back to `jsBundleAssetPath`. When `expo-updates` is enabled in a release app, `UpdatesPackage` supplies its own launch bundle and overrides `jsBundleAssetPath`, so these release steps do not support `expo-updates` yet.
