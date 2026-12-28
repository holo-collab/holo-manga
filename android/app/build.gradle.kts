import com.android.build.api.instrumentation.AsmClassVisitorFactory
import com.android.build.api.instrumentation.ClassContext
import com.android.build.api.instrumentation.ClassData
import com.android.build.api.instrumentation.InstrumentationParameters
import com.android.build.api.instrumentation.InstrumentationScope
import org.objectweb.asm.ClassVisitor
import org.objectweb.asm.MethodVisitor
import org.objectweb.asm.Opcodes
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.serialization")
}

abstract class GeneratedSerializerGuardFactory : AsmClassVisitorFactory<InstrumentationParameters.None> {
    override fun createClassVisitor(classContext: ClassContext, nextClassVisitor: ClassVisitor): ClassVisitor =
        object : ClassVisitor(Opcodes.ASM9, nextClassVisitor) {
            override fun visitMethod(
                access: Int,
                name: String?,
                descriptor: String?,
                signature: String?,
                exceptions: Array<out String>?,
            ): MethodVisitor {
                val mv = super.visitMethod(access, name, descriptor, signature, exceptions)
                return object : MethodVisitor(Opcodes.ASM9, mv) {
                    override fun visitMethodInsn(
                        opcode: Int,
                        owner: String?,
                        methodName: String?,
                        methodDescriptor: String?,
                        isInterface: Boolean,
                    ) {
                        if (
                            opcode == Opcodes.INVOKEINTERFACE &&
                            owner == "kotlinx/serialization/internal/GeneratedSerializer" &&
                            methodName == "typeParametersSerializers" &&
                            methodDescriptor == "()[Lkotlinx/serialization/KSerializer;"
                        ) {
                            super.visitMethodInsn(
                                Opcodes.INVOKESTATIC,
                                "dev/mangareader/app/ExtensionCompat",
                                "typeParametersSerializers",
                                "(Lkotlinx/serialization/internal/GeneratedSerializer;)[Lkotlinx/serialization/KSerializer;",
                                false,
                            )
                        } else {
                            super.visitMethodInsn(opcode, owner, methodName, methodDescriptor, isInterface)
                        }
                    }
                }
            }
        }

    override fun isInstrumentable(classData: ClassData): Boolean =
        classData.className.startsWith("kotlinx.serialization.")
}

android {
    namespace = "dev.mangareader.app"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.mangareader.app"
        targetSdk = 36
        versionCode = 25
        val buildStamp = System.getenv("HOLO_BUILD_STAMP")?.trim()?.takeIf { it.isNotEmpty() }
        versionName = if (buildStamp != null) "0.3.10+$buildStamp" else "0.3.10"
    }

    flavorDimensions += "tier"
    val playSigningProps = Properties().apply {
        val propsFile = file(
            System.getenv("HOLO_PLAY_SIGNING_PROPS")
                ?: "/home/debian/manga-reader-rs-docs/private/play-signing.properties",
        )
        if (propsFile.isFile) propsFile.inputStream().use { load(it) }
    }
    val playKeystorePath = System.getenv("HOLO_PLAY_KEYSTORE") ?: playSigningProps.getProperty("storeFile")
    val playStorePassword = System.getenv("HOLO_PLAY_STORE_PASSWORD") ?: playSigningProps.getProperty("storePassword")
    val playKeyAlias = System.getenv("HOLO_PLAY_KEY_ALIAS") ?: playSigningProps.getProperty("keyAlias")
    val playKeyPassword = System.getenv("HOLO_PLAY_KEY_PASSWORD") ?: playSigningProps.getProperty("keyPassword")
    val hasPlaySigning = !playKeystorePath.isNullOrBlank() &&
        file(playKeystorePath).isFile &&
        !playStorePassword.isNullOrBlank() &&
        !playKeyAlias.isNullOrBlank() &&
        !playKeyPassword.isNullOrBlank()

    signingConfigs {
        if (hasPlaySigning) {
            create("playRelease") {
                storeFile = file(playKeystorePath!!)
                storePassword = playStorePassword
                keyAlias = playKeyAlias
                keyPassword = playKeyPassword
            }
        }
    }

    val buildingPlayRelease = gradle.startParameter.taskNames.any {
        it.contains("PlayRelease", ignoreCase = true)
    }

    productFlavors {
        create("full") {
            dimension = "tier"
            minSdk = 26
            ndk { abiFilters += "arm64-v8a" }
            proguardFile("proguard-rules.pro")
        }
        create("play") {
            dimension = "tier"
            applicationId = "app.holocollab.manga"
            minSdk = 26
            ndk { abiFilters += "arm64-v8a" }
            proguardFile("proguard-play.pro")
        }
        create("liteArm64") {
            dimension = "tier"
            applicationIdSuffix = ".lite"
            versionNameSuffix = "-lite"
            // Android 7 and newer: on 6 the build moves functions out of library interfaces (coroutines' Job.cancel),
            // and the extensions, built for newer phones, call them where they were.
            minSdk = 24
            ndk { abiFilters += "arm64-v8a" }
            proguardFile("proguard-rules.pro")
        }
        create("liteArmv7") {
            dimension = "tier"
            applicationIdSuffix = ".lite"
            versionNameSuffix = "-lite"
            // Android 7 and newer: on 6 the build moves functions out of library interfaces (coroutines' Job.cancel),
            // and the extensions, built for newer phones, call them where they were.
            minSdk = 24
            ndk { abiFilters += "armeabi-v7a" }
            proguardFile("proguard-rules.pro")
        }
    }

    sourceSets {
        getByName("full").java.srcDirs("src/sideload/java")
        getByName("liteArm64") {
            java.srcDirs("src/sideload/java")
            jniLibs.setSrcDirs(listOf("src/lite/jniLibs"))
        }
        getByName("liteArmv7") {
            java.srcDirs("src/sideload/java")
            jniLibs.setSrcDirs(listOf("src/lite/jniLibs"))
        }
        getByName("play").jniLibs.setSrcDirs(listOf("src/play/jniLibs"))
    }

    // Unit tests may call Log and SystemClock: they answer with defaults instead of failing.
    testOptions { unitTests.isReturnDefaultValues = true }

    buildTypes {
        release {
            // Flavor-specific ProGuard rules: sideload flavors keep extension-host ABI via
            // proguard-rules.pro; Play uses slim proguard-play.pro for full R8 DEX optimization.
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
            signingConfig = if (hasPlaySigning && buildingPlayRelease) {
                signingConfigs.getByName("playRelease")
            } else {
                signingConfigs.getByName("debug")
            }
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
    // Qualcomm XLSR 4x Super-Resolution (LiteRT C API + GPU/CPU delegate; QNN NPU download is sideload-only)
    "fullImplementation"("com.google.ai.edge.litert:litert:1.4.2")
    "fullImplementation"("com.google.ai.edge.litert:litert-gpu:1.4.2")
    "playImplementation"("com.google.ai.edge.litert:litert:1.4.2")
    "playImplementation"("com.google.ai.edge.litert:litert-gpu:1.4.2")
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
    implementation("org.conscrypt:conscrypt-android:2.10.0")
    implementation("org.nanohttpd:nanohttpd:2.3.1")
    implementation("io.reactivex:rxjava:1.3.8")
    implementation("uy.kohesive.injekt:injekt-core:1.16.1")
    implementation("androidx.preference:preference-ktx:1.2.1")
    implementation("androidx.core:core-ktx:1.15.0")
}

val checkHoloFfmpeg = tasks.register("checkHoloFfmpeg") {
    val so = file("src/main/jniLibs/arm64-v8a/libholo_ffmpeg.so")
    doLast {
        if (!so.exists()) {
            throw GradleException(
                "Missing android/app/src/main/jniLibs/arm64-v8a/libholo_ffmpeg.so: run `bash tools/build-android-ffmpeg.sh`",
            )
        }
    }
}
tasks.matching { it.name == "preFullDebugBuild" || it.name == "preFullReleaseBuild" }.configureEach {
    dependsOn(checkHoloFfmpeg)
}

val checkPlayHoloFfmpeg = tasks.register("checkPlayHoloFfmpeg") {
    val so = file("src/play/jniLibs/arm64-v8a/libholo_ffmpeg.so")
    doLast {
        if (!so.exists()) {
            throw GradleException(
                "Missing android/app/src/play/jniLibs/arm64-v8a/libholo_ffmpeg.so: copy from src/main/jniLibs/arm64-v8a/libholo_ffmpeg.so",
            )
        }
    }
}
tasks.matching { it.name == "prePlayDebugBuild" || it.name == "prePlayReleaseBuild" }.configureEach {
    dependsOn(checkPlayHoloFfmpeg)
}

// A sideload release build must not be made while the Torrentio add-on's size and sum are still the placeholder
// (the app would have nothing it could check a download against). Play flavor strips Torrentio completely.
val checkTorrentioRelease = tasks.register("checkTorrentioRelease") {
    val source = file("src/sideload/java/dev/mangareader/app/TorrentioAddon.kt")
    doLast {
        val text = source.readText()
        val block = text.substringAfter("// RELEASE VALUES BEGIN").substringBefore("// RELEASE VALUES END")
        if (block.contains("FILL-IN-AT-RELEASE")) {
            throw GradleException(
                "The Torrentio add-on's size and sha256 are not filled in (TorrentioAddon.kt, RELEASE VALUES). " +
                    "Fill them in from the published release.",
            )
        }
    }
}
tasks.matching {
    it.name.startsWith("pre") && it.name.endsWith("ReleaseBuild") && !it.name.contains("Play")
}.configureEach { dependsOn(checkTorrentioRelease) }

androidComponents {
    onVariants(selector().withFlavor("tier" to "play")) { variant ->
        variant.packaging.jniLibs.useLegacyPackaging.set(false)
    }
    onVariants { variant ->
        if (variant.minSdk.apiLevel < 24) {
            variant.instrumentation.transformClassesWith(
                GeneratedSerializerGuardFactory::class.java,
                InstrumentationScope.ALL,
            ) { }
            variant.unitTest?.instrumentation?.transformClassesWith(
                GeneratedSerializerGuardFactory::class.java,
                InstrumentationScope.ALL,
            ) { }
        }
    }
}
