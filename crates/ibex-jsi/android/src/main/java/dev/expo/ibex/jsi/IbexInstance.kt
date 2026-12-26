package dev.expo.ibex.jsi

import android.content.res.AssetManager
import com.facebook.jni.HybridData
import com.facebook.jni.annotations.DoNotStrip
import com.facebook.react.runtime.JSRuntimeFactory
import com.facebook.soloader.SoLoader

/**
 * React Native [JSRuntimeFactory] backed by Ibex (`ibex-jsi`).
 *
 * Calls [SoLoader.loadLibrary] for `ibexinstancejni` during class initialization, so callers must
 * initialize React Native / SoLoader (for example via `loadReactNative(this)`) before instantiating
 * [IbexInstance] or invoking any companion prewarm helper.
 *
 * @param maxHeapBytes Optional maximum JS heap size in bytes (`0` uses the VM default).
 */
public class IbexInstance @JvmOverloads constructor(
  maxHeapBytes: Long = 0L
) : JSRuntimeFactory(initHybrid(maxHeapBytes)) {
  public companion object {
    @JvmStatic
    @DoNotStrip
    protected external fun initHybrid(maxHeapBytes: Long): HybridData

    /**
     * Begins asynchronous read-only mmap and Stage-1/Stage-2 verification of an immutable `.ibc` or
     * `IBXB` bytecode file on background threads.
     *
     * Must be called after `loadReactNative(this)` initializes SoLoader.
     *
     * @return `true` if prewarming started or the same unchanged file is already cached, or `false`
     *   if the path is invalid, unreadable, or not `IBC0`/`IBXB` bytecode.
     */
    @JvmStatic
    @DoNotStrip
    public external fun prewarmFile(filePath: String): Boolean

    /**
     * Begins asynchronous zero-copy Stage-1/Stage-2 verification of an uncompressed `.ibc` or
     * `IBXB` bytecode APK asset on background threads.
     *
     * Must be called after `loadReactNative(this)` initializes SoLoader. The asset must be stored
     * uncompressed in the APK (for example via `androidResources { noCompress += ["ibc"] }`);
     * compressed assets are skipped with a log warning rather than inflated on the calling thread.
     *
     * @param assetManager Application [AssetManager] (a JNI global reference is retained until
     *   native verification and runtime ownership finish).
     * @param assetName Asset path relative to `assets/` (an optional `"assets://"` prefix is
     *   stripped).
     * @return `true` if prewarming started, or `false` if the asset is missing, compressed, or not
     *   `IBC0`/`IBXB` bytecode.
     */
    @JvmStatic
    @DoNotStrip
    public external fun prewarmAsset(assetManager: AssetManager, assetName: String): Boolean

    /**
     * Evicts and cancels any cached prewarm job. Must be called after SoLoader is initialized.
     */
    @JvmStatic
    @DoNotStrip
    public external fun clearPrewarmCache()

    init {
      SoLoader.loadLibrary("ibexinstancejni")
    }
  }
}
