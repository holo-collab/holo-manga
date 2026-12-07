plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.serialization")
}

android {
    namespace = "dev.mangareader.app"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.mangareader.app"
        minSdk = 26
        targetSdk = 36
        versionCode = 10
        versionName = "0.6.1"
        ndk { abiFilters += "arm64-v8a" }
    }

    buildTypes {
        release {
            // Keep extension-host ABI intact for dynamically loaded Mihon/Tachiyomi APKs!
            isMinifyEnabled = false
            isShrinkResources = false
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions {
        jvmTarget = "17"
        freeCompilerArgs += listOf("-Xcontext-parameters")
    }
    packaging {
        jniLibs { useLegacyPackaging = true }
        resources {
            excludes += "META-INF/versions/9/OSGI-INF/MANIFEST.MF"
        }
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20231013")
    // Qualcomm XLSR 4x Super-Resolution (LiteRT C API + QNN NPU Delegate loaded in pure Rust)
    implementation("com.google.ai.edge.litert:litert:1.4.2")
    implementation("com.google.ai.edge.litert:litert-gpu:1.4.2")
    // Qualcomm's QNN delegate is not open source: NpuRuntime downloads it with the QNN runtime.

    // Mihon / Tachiyomi extension binary-compatible host dependencies
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.8.1")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json-okio:1.8.1")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-protobuf:1.8.1")
    implementation("com.squareup.okhttp3:okhttp:5.3.2")
    implementation("com.squareup.okhttp3:okhttp-brotli:5.3.2")
    implementation("com.squareup.okhttp3:okhttp-zstd:5.3.2")
    implementation("com.squareup.okhttp3:okhttp-dnsoverhttps:5.3.2")
    implementation("org.jsoup:jsoup:1.19.1")
    implementation("org.nanohttpd:nanohttpd:2.3.1")
    implementation("androidx.media3:media3-exoplayer:1.9.2")
    implementation("androidx.media3:media3-exoplayer-hls:1.9.2")
    // Sound decoder for ac3, eac3, dts and truehd (Media3's own FFmpeg module, LGPL build).
    // Built by tools/build-ffmpeg-decoder.sh; the AAR is a build product and is not in git.
    // A missing file stops only the tasks that build the app (see checkFfmpegDecoder below), not
    // Gradle's own set-up, so clean, tasks and the like work without it.
    implementation(files(file("libs/media3-decoder-ffmpeg-lgpl.aar")))
    implementation("io.reactivex:rxjava:1.3.8")
    implementation("uy.kohesive.injekt:injekt-core:1.16.1")
    implementation("androidx.preference:preference-ktx:1.2.1")
    implementation("androidx.core:core-ktx:1.15.0")
}

val checkFfmpegDecoder = tasks.register("checkFfmpegDecoder") {
    val aar = file("libs/media3-decoder-ffmpeg-lgpl.aar")
    doLast {
        if (!aar.exists()) {
            throw GradleException("Missing android/app/libs/media3-decoder-ffmpeg-lgpl.aar: run tools/build-ffmpeg-decoder.sh")
        }
    }
}
tasks.matching { it.name == "preBuild" }.configureEach { dependsOn(checkFfmpegDecoder) }

// A release build must not be made while the Torrentio add-on's size and sum are still the placeholder
// (the app would have nothing it could check a download against). HOLO_TORRENTIO_UNPUBLISHED=1 lets a
// test or preview build through: that app then refuses the download ("not published yet").
val checkTorrentioRelease = tasks.register("checkTorrentioRelease") {
    val source = file("src/main/java/dev/mangareader/app/TorrentioAddon.kt")
    val skip = System.getenv("HOLO_TORRENTIO_UNPUBLISHED") == "1"
    doLast {
        val text = source.readText()
        val block = text.substringAfter("// RELEASE VALUES BEGIN").substringBefore("// RELEASE VALUES END")
        if (!skip && block.contains("FILL-IN-AT-RELEASE")) {
            throw GradleException(
                "The Torrentio add-on's size and sha256 are not filled in (TorrentioAddon.kt, RELEASE VALUES). " +
                    "Fill them in at release, or set HOLO_TORRENTIO_UNPUBLISHED=1 for a build that cannot download it.",
            )
        }
    }
}
tasks.matching { it.name == "preReleaseBuild" }.configureEach { dependsOn(checkTorrentioRelease) }
