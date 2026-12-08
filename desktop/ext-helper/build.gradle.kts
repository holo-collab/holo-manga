// The Java side of desktop extensions: runs Mihon / Aniyomi extensions for the desktop
// app, which starts it and talks to it over stdin/stdout (see crates/ext-host).
plugins {
    kotlin("jvm") version "2.1.20"
    kotlin("plugin.serialization") version "2.1.20"
}

kotlin {
    jvmToolchain(21)
    compilerOptions { freeCompilerArgs.addAll("-Xcontext-parameters") }
}

// The extension API classes are shared with the Android app rather than copied, and so
// is the stream relay. Only the
// network setup differs on desktop (encrypted DNS, the browser window's identity per site),
// so the Android NetworkHelper is left out and src/main/kotlin has the desktop one.
val sharedSources = tasks.register<Sync>("sharedSources") {
    from("../../android/app/src/main/java") {
        include("eu/**", "tachiyomi/**", "mihon/**", "androidx/**")
        // The phone's stream relay and read-ahead are plain Java and OkHttp: the desktop player uses them too.
        include("dev/mangareader/app/StreamProxy.kt", "dev/mangareader/app/ReadAhead.kt", "dev/mangareader/app/ByteLru.kt")
        // What the relay needs to name a stream kind and keep addresses out of logs.
        include("dev/mangareader/app/StreamKind.kt", "dev/mangareader/app/LogSafe.kt")
        // Saving an episode for offline viewing, as the phone does it.
        include("dev/mangareader/app/EpisodeDownloader.kt", "dev/mangareader/app/DownloadCancels.kt")
        // How a source's search filters become the list the app draws, and back.
        include("dev/mangareader/app/SourceFilters.kt")
        // Tracker updates for self-hosted servers travel through a source's own client.
        include("dev/mangareader/app/TrackerGateCore.kt")
        // How a title's details are asked of an extension, the same on both hosts.
        include("dev/mangareader/app/ExtensionCalls.kt")
        exclude("eu/kanade/tachiyomi/network/NetworkHelper.kt", "eu/kanade/tachiyomi/network/JavaScriptEngine.kt")
    }
    into(layout.buildDirectory.dir("shared-src"))
}
sourceSets.main { kotlin.srcDir(sharedSources) }

dependencies {
    // What extensions expect the app to provide (keep in step with android/app/build.gradle.kts).
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-core:1.11.0")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json:1.8.1")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-json-okio:1.8.1")
    implementation("org.jetbrains.kotlinx:kotlinx-serialization-protobuf:1.8.1")
    implementation("com.squareup.okhttp3:okhttp:5.3.2")
    implementation("com.squareup.okhttp3:okhttp-brotli:5.3.2")
    implementation("com.squareup.okhttp3:okhttp-zstd:5.3.2")
    implementation("com.squareup.okhttp3:okhttp-dnsoverhttps:5.3.2")
    implementation("org.jsoup:jsoup:1.19.1")
    implementation("org.nanohttpd:nanohttpd:2.3.1")
    implementation("io.reactivex:rxjava:1.3.8")
    implementation("uy.kohesive.injekt:injekt-core:1.16.1")
    implementation("org.json:json:20231013")
    // Turns an extension's Android code into desktop Java code.
    implementation("de.femtopedia.dex2jar:dex-translator:2.4.39")

    testImplementation(kotlin("test"))
    testImplementation("junit:junit:4.13.2")
}

tasks.test {
    useJUnit()
    // Extension settings, cookies and caches written by tests stay out of the project.
    systemProperty("holo.data", layout.buildDirectory.dir("test-data").get().asFile.path)
}

// The helper and every library it needs, in one folder the desktop app starts it from.
// Kept in step exactly, so a dropped library leaves no stale copy behind.
tasks.register<Sync>("dist") {
    dependsOn("jar")
    from(configurations.runtimeClasspath)
    from(tasks.named("jar"))
    into(layout.buildDirectory.dir("dist"))
}
