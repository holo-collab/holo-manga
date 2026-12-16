# Preserve metadata and generics needed by Kotlin serialization and reflection.
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod,SourceFile,LineNumberTable

# Never rename or strip JNI native methods (libmangareader, libzstd-kmp, ffmpegJNI, litert, etc.).
-keepclasseswithmembernames,includedescriptorclasses class * {
    native <methods>;
}

# Preserve all app classes, Manifest components, and Rust -> Kotlin JNI callbacks.
-keep class dev.mangareader.app.** { *; }

# Preserve Mihon / Tachiyomi / Aniyomi extension host binary ABI.
-keep class eu.kanade.** { *; }
-keep class mihon.** { *; }
-keep class tachiyomi.** { *; }
-keep class androidx.compose.runtime.** { *; }

# Extension-exposed libraries called dynamically by loaded `.ext` APKs at runtime.
-keep class okhttp3.** { *; }
-keep class okio.** { *; }
-keep class com.squareup.zstd.** { *; }
-keep class org.conscrypt.** { *; }
-keep class org.jsoup.** { *; }
-keep class rx.** { *; }
-keep class uy.kohesive.injekt.** { *; }
-keep class kotlinx.serialization.** { *; }
-keep class kotlinx.coroutines.** { *; }
-keep class kotlin.** { *; }
-keep class androidx.preference.** { *; }
-keep class org.nanohttpd.** { *; }

# Full-tier native bridges (LiteRT + Media3 FFmpeg audio decoder).
-keep class com.google.ai.edge.litert.** { *; }
-keep class androidx.media3.decoder.ffmpeg.** { *; }

# Optional platform / JVM classes referenced conditionally by OkHttp, Okio, and AndroidX.
-dontwarn okhttp3.**
-dontwarn okio.**
-dontwarn org.bouncycastle.**
-dontwarn org.openjsse.**
-dontwarn javax.annotation.**
-dontwarn java.lang.invoke.**
-dontwarn org.codehaus.mojo.**
-dontwarn com.google.errorprone.**
-dontwarn kotlin.**
-dontwarn kotlinx.**
-dontwarn android.window.**
-dontwarn org.jspecify.annotations.**
