# Slim R8 rules for the Google Play (`play`) flavor.
# Play runs JS extensions inside Rust QuickJS (`holo-ext-js`) and does NOT load third-party
# Android `.apk` extensions, so R8 can shrink, optimize, and obfuscate Kotlin/OkHttp/Coroutines/
# Serialization/RxJava/Jsoup/Preference/Injekt instead of preserving the Mihon APK binary ABI.

# Preserve stack traces and generic signatures needed by Injekt FullTypeReference & reflection.
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod,SourceFile,LineNumberTable

# Never rename or strip JNI native methods (libmangareader, libzstd-kmp, conscrypt, litert, etc.).
-keepclasseswithmembernames,includedescriptorclasses class * {
    native <methods>;
}

# Preserve Rust -> Kotlin JNI callbacks invoked from crates/app via CallMethod / CallStaticMethod.
-keepclassmembers,includedescriptorclasses class dev.mangareader.app.MainActivity {
    *** on*(...);
    *** saf*(...);
}
-keepclassmembers,includedescriptorclasses class dev.mangareader.app.BackgroundHost {
    *** on*(...);
}
-keep class dev.mangareader.app.TrackerGate {
    public static *** request(...);
    public static *** setting(...);
}

# Preserve Injekt generic type-token superclass and anonymous subclasses in R8 Full Mode.
-keep,allowobfuscation class uy.kohesive.injekt.api.FullTypeReference { *; }
-keep,allowobfuscation class * extends uy.kohesive.injekt.api.FullTypeReference

# Preserve JNI-referenced zstd-kmp classes looked up by name in libzstd-kmp.so.
-keep class com.squareup.zstd.ZstdCompressor { *; }
-keep class com.squareup.zstd.ZstdDecompressor { *; }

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
