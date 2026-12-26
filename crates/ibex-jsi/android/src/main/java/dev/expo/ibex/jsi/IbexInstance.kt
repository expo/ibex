package dev.expo.ibex.jsi

import android.content.res.AssetManager
import com.facebook.jni.HybridData
import com.facebook.jni.annotations.DoNotStrip
import com.facebook.react.runtime.JSRuntimeFactory
import com.facebook.soloader.SoLoader

public class IbexInstance @JvmOverloads constructor(
  maxHeapBytes: Long = 0L
) : JSRuntimeFactory(initHybrid(maxHeapBytes)) {
  public companion object {
    @JvmStatic
    @DoNotStrip
    protected external fun initHybrid(maxHeapBytes: Long): HybridData

    @JvmStatic
    @DoNotStrip
    public external fun prewarmFile(filePath: String): Boolean

    @JvmStatic
    @DoNotStrip
    public external fun prewarmAsset(assetManager: AssetManager, assetName: String): Boolean

    @JvmStatic
    @DoNotStrip
    public external fun clearPrewarmCache()

    init {
      SoLoader.loadLibrary("ibexinstancejni")
    }
  }
}
