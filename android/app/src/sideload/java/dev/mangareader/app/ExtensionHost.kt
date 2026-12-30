package dev.mangareader.app

import android.content.Context
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Rect
import android.os.Build
import android.util.Log
import dalvik.system.PathClassLoader
import eu.kanade.tachiyomi.animesource.AnimeCatalogueSource
import eu.kanade.tachiyomi.animesource.AnimeSource
import eu.kanade.tachiyomi.animesource.AnimeSourceFactory
import eu.kanade.tachiyomi.animesource.ConfigurableAnimeSource
import eu.kanade.tachiyomi.animesource.model.Hoster
import eu.kanade.tachiyomi.animesource.model.Hoster.Companion.toHosterList
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.animesource.model.Video
import eu.kanade.tachiyomi.animesource.model.SEpisode
import eu.kanade.tachiyomi.animesource.online.AnimeHttpSource
import eu.kanade.tachiyomi.network.NetworkHelper
import eu.kanade.tachiyomi.network.awaitSuccess
import eu.kanade.tachiyomi.source.ConfigurableSource
import eu.kanade.tachiyomi.source.CatalogueSource
import eu.kanade.tachiyomi.source.Source
import eu.kanade.tachiyomi.source.SourceFactory
import eu.kanade.tachiyomi.source.model.FilterList
import eu.kanade.tachiyomi.source.model.Page
import eu.kanade.tachiyomi.source.model.SChapter
import eu.kanade.tachiyomi.source.model.SManga
import eu.kanade.tachiyomi.source.model.SMangaUpdate
import eu.kanade.tachiyomi.source.online.HttpSource
import okhttp3.HttpUrl.Companion.toHttpUrlOrNull
import okhttp3.Request
import org.json.JSONArray
import org.json.JSONObject
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import java.io.ByteArrayOutputStream
import java.io.File
import java.nio.ByteBuffer
import java.util.concurrent.ConcurrentHashMap

/**
 * Loads real Mihon / Tachiyomi extension APKs (both system-installed and private `.ext` files)
 * and executes source queries + image fetches on background IO threads.
 */
class ExtensionHost(private val context: Context) {
    companion object {
        /** The live host, so the extension settings screen can reach the loaded sources. */
        @Volatile var current: ExtensionHost? = null
        private const val TAG = "HoloMangaExt"
        const val UPDATES_PER_SOURCE = 1
        const val UPDATES_OVERALL = 6
        private const val EXTENSION_FEATURE = "tachiyomi.extension"
        private const val META_CLASS = "tachiyomi.extension.class"
        private const val META_NSFW = "tachiyomi.extension.nsfw"
        private const val PRIVATE_EXT_SUFFIX = ".ext"
        private const val ANIME_FEATURE = "tachiyomi.animeextension"
        private const val ANIME_META_CLASS = "tachiyomi.animeextension.class"
        private const val ANIME_META_NSFW = "tachiyomi.animeextension.nsfw"
    }

    data class LoadedAnime(
        val source: AnimeSource,
        val pkgName: String,
        val isNsfw: Boolean,
    )

    private val animeSources = ConcurrentHashMap<Long, LoadedAnime>()

    /** The Torrentio add-on's reserved sources and `tio|` tokens never reach the extensions below; the add-on starts on first use. */
    private val tio get() = TorrentioRoute.of(context)

    /** The source object behind an id, manga or anime (for settings screens). */
    fun sourceObject(sourceId: Long): Any? = resolveSource(sourceId)?.source ?: animeSources[sourceId]?.source

    @Volatile private var lastSourcesJson: String? = null

    /** Loads the installed extensions if nothing has yet (a closed-app job starts without them). */
    fun ensureLoaded() {
        if (!loadedOnce) synchronized(this) { if (!loadedOnce) reloadExtensions() }
    }

    @Synchronized
    fun ensureLoadedJson(): String =
        if (loadedOnce && lastSourcesJson != null) lastSourcesJson!! else reloadExtensions()

    /** The saved settings of a loaded source, null when no extension is loaded for it. */
    fun preferencesOf(sourceId: Long, name: String): android.content.SharedPreferences? =
        if (sourceObject(sourceId) == null) null else context.getSharedPreferences(name, Context.MODE_PRIVATE)

    fun sourceName(sourceId: Long): String =
        resolveSource(sourceId)?.source?.name ?: animeSources[sourceId]?.source?.name ?: "Extension settings"

    fun openSourceSettings(ctx: Context, sourceId: Long) {
        val name = sourceName(sourceId)
        ctx.startActivity(
            android.content.Intent(ctx, ExtensionSettingsActivity::class.java)
                .putExtra(ExtensionSettingsActivity.EXTRA_SOURCE_ID, sourceId)
                .putExtra(ExtensionSettingsActivity.EXTRA_TITLE, name),
        )
    }

    data class LoadedSource(
        val source: Source,
        val pkgName: String,
        val isNsfw: Boolean,
    )

    private class CachedPackage(
        val apkPath: String,
        val version: Long,
        val manga: List<LoadedSource>,
        val anime: List<LoadedAnime>,
        val error: String?,
    )

    private val sources = ConcurrentHashMap<Long, LoadedSource>()
    private val sourceAliases = ConcurrentHashMap<Long, LoadedSource>()
    private val installedVersions = ConcurrentHashMap<String, Long>()
    /** The versions of every extension file found at the last load, loaded or not. */
    private val fileVersions = ConcurrentHashMap<String, Long>()
    /** Why an extension file gave no sources at the last load. */
    private val loadErrors = ConcurrentHashMap<String, String>()
    private val sourcesPerPackage = ConcurrentHashMap<String, Int>()
    private val packageCache = HashMap<String, CachedPackage>()
    // Pin loaded ClassLoaders for the process lifetime so Android 8.x ART ProfileSaver /
    // JitCodeCache never dereferences a collected DexFile/DexCache after reloadExtensions().
    private val retainedLoaders = ArrayList<ClassLoader>()
    private val network: NetworkHelper get() = Injekt.get()
    private val pageCacheWriter = java.util.concurrent.Executors.newSingleThreadExecutor { r ->
        Thread(r, "holo-page-cache").apply {
            isDaemon = true
            priority = Thread.MIN_PRIORITY + 1
        }
    }

    /** The shared client (cookies, Cloudflare solving, default User-Agent). */
    fun httpClient(): okhttp3.OkHttpClient = network.client

    /** Clean HTTP/2 client for in-process JS extensions (no WebView CookieJar IPC or blocking interceptors). */
    fun jsHttpClient(): okhttp3.OkHttpClient = network.jsClient

    private fun resolveSource(sourceId: Long): LoadedSource? =
        sources[sourceId] ?: sourceAliases[sourceId]

    private fun privateExtDir(): File = File(context.filesDir, "exts").apply { mkdirs() }

    /**
     * Discovers and instantiates all installed Tachiyomi / Mihon extensions (system APKs + private `.ext`).
     * Returns a JSON array describing all loaded sources for Rust.
     */
    private fun applyLangDefaults(s: Source) {
        if (s is ConfigurableSource) {
            runCatching { LanguageDefaults.apply(context.getSharedPreferences("source_${s.id}", Context.MODE_PRIVATE), s.lang) }
        }
    }

    @Volatile private var loadedOnce = false

    /** The extensions installed right now (Android's own packages, and our private copies), newest version of each. */
    private fun collectCandidates(): LinkedHashMap<String, Pair<PackageInfo, String>> {
        val pm = context.packageManager
        val flags = PackageManager.GET_CONFIGURATIONS or PackageManager.GET_META_DATA

        val candidates = LinkedHashMap<String, Pair<PackageInfo, String>>()

        // 1. System-installed extension APKs
        try {
            @Suppress("DEPRECATION")
            val pkgs = if (Build.VERSION.SDK_INT >= 33) {
                pm.getInstalledPackages(PackageManager.PackageInfoFlags.of(flags.toLong()))
            } else {
                pm.getInstalledPackages(flags)
            }
            for (pi in pkgs) {
                if (isExtension(pi)) {
                    val apkPath = pi.applicationInfo?.sourceDir ?: continue
                    candidates[pi.packageName] = pi to apkPath
                }
            }
        } catch (t: Throwable) {
            Log.e(TAG, "Failed scanning installed packages", t)
        }

        // 2. Private `.ext` extensions downloaded directly from repos into filesDir/exts/
        val extDir = privateExtDir()
        val oldFilesByPkg = mutableMapOf<String, MutableList<Pair<Long, File>>>()
        extDir.listFiles()?.filter { it.isFile && it.name.endsWith(PRIVATE_EXT_SUFFIX) }?.forEach { f ->
            try {
                // Android 14+ requires dynamically loaded DEX files to be read-only
                f.setWritable(false, false)
                @Suppress("DEPRECATION")
                val pi = if (Build.VERSION.SDK_INT >= 33) {
                    pm.getPackageArchiveInfo(f.absolutePath, PackageManager.PackageInfoFlags.of(flags.toLong()))
                } else {
                    pm.getPackageArchiveInfo(f.absolutePath, flags)
                }
                if (pi != null && isExtension(pi)) {
                    val existing = candidates[pi.packageName]
                    val newVer = versionCodeOf(pi)
                    oldFilesByPkg.getOrPut(pi.packageName) { mutableListOf() }.add(newVer to f)
                    if (existing == null || newVer > versionCodeOf(existing.first)) {
                        candidates[pi.packageName] = pi to f.absolutePath
                    }
                }
            } catch (t: Throwable) {
                Log.w(TAG, "Skipping private ext ${f.name}: ${t.message}")
            }
        }
        // Only prune superseded private extension files on cold start before any DexClassLoader maps them.
        if (!loadedOnce) {
            for ((pkg, files) in oldFilesByPkg) {
                val activePath = candidates[pkg]?.second
                for ((_, f) in files) {
                    if (f.absolutePath != activePath) {
                        f.setWritable(true, false)
                        f.delete()
                    }
                }
            }
        }

        return candidates
    }

    @Synchronized
    fun reloadExtensions(): String {
        loadedOnce = true

        val candidates = collectCandidates()
        val nextSources = HashMap<Long, LoadedSource>()
        val nextAnime = HashMap<Long, LoadedAnime>()
        val nextFileVersions = HashMap<String, Long>()
        val nextLoadErrors = HashMap<String, String>()
        val nextSourcesPerPackage = HashMap<String, Int>()

        // Drop cache entries for uninstalled extensions (retainedLoaders still pins their DexFiles).
        packageCache.keys.retainAll(candidates.keys)

        for ((pkg, pair) in candidates) {
            val (pi, apkPath) = pair
            val ver = versionCodeOf(pi)
            nextFileVersions[pkg] = ver
            val cached = packageCache[pkg]?.takeIf { it.apkPath == apkPath && it.version == ver }
                ?: loadExtensionPackage(pi, apkPath, ver).also { packageCache[pkg] = it }
            for (ls in cached.manga) {
                nextSources[ls.source.id] = ls
                applyLangDefaults(ls.source)
            }
            for (la in cached.anime) {
                nextAnime[la.source.id] = la
            }
            val count = cached.manga.size + cached.anime.size
            if (count > 0) nextSourcesPerPackage[pkg] = count
            if (cached.error != null) nextLoadErrors[pkg] = cached.error
        }
        val nextInstalledVersions = ExtLoad.loadedVersions(nextFileVersions, nextSourcesPerPackage)
        for (pkg in nextFileVersions.keys - nextInstalledVersions.keys) {
            Log.w(TAG, "Extension $pkg is on disk but gave no sources: ${nextLoadErrors[pkg] ?: "no reason"}")
        }

        // Alias TachiyomiSY built-in E-Hentai (6901) and ExHentai (6902) to the installed
        // Mihon E-Hentai extension so TachiyomiSY backups open, refresh, and read directly.
        val nextAliases = HashMap<Long, LoadedSource>()
        val ehSource = nextSources.values.firstOrNull {
            it.source.name.equals("E-Hentai", ignoreCase = true) && it.source.lang.equals("all", ignoreCase = true)
        } ?: nextSources.values.firstOrNull {
            it.source.name.equals("E-Hentai", ignoreCase = true)
        } ?: nextSources.values.firstOrNull {
            it.pkgName.contains("ehentai", ignoreCase = true)
        }
        val exhSource = nextSources.values.firstOrNull {
            it.source.name.equals("ExHentai", ignoreCase = true) && it.source.lang.equals("all", ignoreCase = true)
        } ?: nextSources.values.firstOrNull {
            it.source.name.equals("ExHentai", ignoreCase = true)
        } ?: ehSource
        if (ehSource != null && !nextSources.containsKey(6901L)) {
            nextAliases[6901L] = ehSource
        }
        if (exhSource != null && !nextSources.containsKey(6902L)) {
            nextAliases[6902L] = exhSource
        }

        // Publish into live maps after everything is loaded so concurrent readers never observe empty clears.
        sources.clear(); sources.putAll(nextSources)
        animeSources.clear(); animeSources.putAll(nextAnime)
        sourceAliases.clear(); sourceAliases.putAll(nextAliases)
        fileVersions.clear(); fileVersions.putAll(nextFileVersions)
        loadErrors.clear(); loadErrors.putAll(nextLoadErrors)
        sourcesPerPackage.clear(); sourcesPerPackage.putAll(nextSourcesPerPackage)
        installedVersions.clear(); installedVersions.putAll(nextInstalledVersions)

        val arr = JSONArray()
        val sorted = sources.values.sortedWith(
            compareBy<LoadedSource>({ it.source.lang.lowercase() }, { it.source.name.lowercase() })
        )
        for (ls in sorted) {
            val s = ls.source
            val cat = s as? CatalogueSource
            val http = s as? HttpSource
            arr.put(JSONObject().apply {
                put("id", s.id)
                put("name", s.name)
                put("lang", s.lang)
                put("pkg_name", ls.pkgName)
                put("supports_latest", cat?.supportsLatest ?: false)
                put("is_nsfw", ls.isNsfw)
                put("is_local", false)
                put("base_url", http?.baseUrl ?: "")
                put("kind", 0)
                put("configurable", s is ConfigurableSource)
            })
        }
        val sortedAnime = animeSources.values.sortedWith(
            compareBy<LoadedAnime>({ it.source.lang.lowercase() }, { it.source.name.lowercase() })
        )
        for (la in sortedAnime) {
            val s = la.source
            arr.put(JSONObject().apply {
                put("id", s.id)
                put("name", s.name)
                put("lang", s.lang)
                put("pkg_name", la.pkgName)
                put("supports_latest", (s as? AnimeCatalogueSource)?.supportsLatest ?: false)
                put("is_nsfw", la.isNsfw)
                put("is_local", false)
                put("base_url", (s as? AnimeHttpSource)?.baseUrl ?: "")
                put("kind", 1)
                put("configurable", s is ConfigurableAnimeSource)
            })
        }
        Log.i(TAG, "Loaded ${sources.size} Mihon sources and ${animeSources.size} anime sources from ${candidates.size} extension APKs")
        val json = arr.toString()
        lastSourcesJson = json
        return json
    }

    private fun isExtension(pi: PackageInfo): Boolean {
        return pi.reqFeatures?.any { it.name == EXTENSION_FEATURE || it.name == ANIME_FEATURE } == true
    }

    private fun isAnimeExtension(pi: PackageInfo): Boolean =
        pi.reqFeatures?.any { it.name == ANIME_FEATURE } == true

    private fun versionCodeOf(pi: PackageInfo): Long {
        return if (Build.VERSION.SDK_INT >= 28) pi.longVersionCode else @Suppress("DEPRECATION") pi.versionCode.toLong()
    }

    private fun loadExtensionPackage(pi: PackageInfo, apkPath: String, ver: Long): CachedPackage {
        val meta = pi.applicationInfo?.metaData ?: return CachedPackage(
            apkPath, ver, emptyList(), emptyList(), "the file has no extension details"
        )
        val anime = isAnimeExtension(pi)
        val classNames = meta.getString(if (anime) ANIME_META_CLASS else META_CLASS)
            ?.split(";")?.map { it.trim() }?.filter { it.isNotEmpty() } ?: return CachedPackage(
                apkPath, ver, emptyList(), emptyList(), "the file names no source classes"
            )
        val isNsfw = meta.getInt(if (anime) ANIME_META_NSFW else META_NSFW, 0) == 1
        val libDir = pi.applicationInfo?.nativeLibraryDir
        val mangaOut = ArrayList<LoadedSource>()
        val animeOut = ArrayList<LoadedAnime>()
        var lastErr: String? = null
        try {
            val loader = PathClassLoader(apkPath, libDir, context.classLoader)
            retainedLoaders.add(loader)
            for (rawClass in classNames) {
                val fqcn = if (rawClass.startsWith(".")) pi.packageName + rawClass else rawClass
                try {
                    val obj = Class.forName(fqcn, false, loader).getDeclaredConstructor().newInstance()
                    when (obj) {
                        is Source -> mangaOut.add(LoadedSource(obj, pi.packageName, isNsfw))
                        is SourceFactory -> {
                            for (s in obj.createSources()) {
                                mangaOut.add(LoadedSource(s, pi.packageName, isNsfw))
                            }
                        }
                        is AnimeSource -> animeOut.add(LoadedAnime(obj, pi.packageName, isNsfw))
                        is AnimeSourceFactory -> {
                            for (s in obj.createSources()) {
                                animeOut.add(LoadedAnime(s, pi.packageName, isNsfw))
                            }
                        }
                        else -> Log.w(TAG, "Unknown extension class type: $fqcn")
                    }
                } catch (t: Throwable) {
                    Log.e(TAG, "Failed instantiating $fqcn (${pi.packageName}): ${t.javaClass.simpleName}: ${t.message}")
                    lastErr = "${t.javaClass.simpleName}: ${t.message}".take(300)
                }
            }
        } catch (t: Throwable) {
            Log.e(TAG, "Failed creating ClassLoader for ${pi.packageName}: ${t.message}")
            lastErr = "${t.javaClass.simpleName}: ${t.message}".take(300)
        }
        return CachedPackage(apkPath, ver, mangaOut, animeOut, lastErr)
    }

    /** The source's filters as a list for the app ("[]" when it has none). */
    fun sourceFilters(sourceId: Long): String = if (tio.owns(sourceId)) tio.filters() else try {
        animeSources[sourceId]?.let { return SourceFilters.animeToJson(it.source.getFilterList()) }
        val cat = resolveSource(sourceId)?.source as? CatalogueSource ?: return "[]"
        SourceFilters.toJson(cat.getFilterList())
    } catch (t: Throwable) {
        Log.e(TAG, "sourceFilters($sourceId) failed", t)
        "[]"
    }

    fun fetchSourceFeed(sourceId: Long, feedKind: Int, query: String, page: Int, filtersJson: String = ""): Triple<String, Boolean, String> {
        if (tio.owns(sourceId)) return tio.feed(sourceId, feedKind, query, page)
        animeSources[sourceId]?.let { return fetchAnimeFeed(sourceId, it, feedKind, query, page, filtersJson) }
        val loaded = resolveSource(sourceId) ?: return Triple("[]", false, "This extension isn't installed any more")
        val cat = loaded.source as? CatalogueSource ?: return Triple("[]", false, "Source cannot be browsed")
        return try {
            val mp = kotlinx.coroutines.runBlocking {
                kotlinx.coroutines.withTimeout(30_000L) {
                    when (feedKind) {
                        0 -> cat.getPopularManga(page)
                        1 -> cat.getLatestUpdates(page)
                        else -> {
                            val filters = cat.getFilterList()
                            if (filtersJson.isNotEmpty()) SourceFilters.apply(filters, filtersJson)
                            cat.getSearchManga(page, query, filters)
                        }
                    }
                }
            }
            val arr = JSONArray()
            for (m in mp.mangas) {
                arr.put(mangaToJson(sourceId, m))
            }
            Triple(arr.toString(), mp.hasNextPage, "")
        } catch (t: Throwable) {
            Log.e(TAG, "fetchSourceFeed($sourceId) failed", t)
            Triple("[]", false, friendlyError(t).ifBlank { t.javaClass.simpleName })
        }
    }

    private val mangaUpdateLocks = ConcurrentHashMap<String, Any>()
    private val foregroundUpdates = ExtensionCalls.ForegroundUpdateCache()

    fun markMangaDetailsRequested(sourceId: Long, mangaUrl: String) {
        foregroundUpdates.markDetailsRequested(sourceId, mangaUrl)
    }
    // Safe per-source rate-limit guards:
    // - Updates: max UPDATES_PER_SOURCE concurrent requests per source + 250ms polite spacing between starts
    // - Reader pages: max 3 concurrent image fetches per source (3x faster dual-page/preload without hitting 429s)
    private val sourceUpdatePermits = ConcurrentHashMap<Long, java.util.concurrent.Semaphore>()
    private val sourceLastUpdateMs = ConcurrentHashMap<Long, Long>()
    private val sourceSpacingLocks = ConcurrentHashMap<Long, Any>()
    private val sourcePagePermits = ConcurrentHashMap<Long, java.util.concurrent.Semaphore>()

    private fun mangaLock(sourceId: Long, mangaUrl: String): Any =
        mangaUpdateLocks.computeIfAbsent("$sourceId:$mangaUrl") { Any() }

    private inline fun <T> withSourceUpdatePermit(sourceId: Long, block: () -> T): T {
        val sem = sourceUpdatePermits.computeIfAbsent(sourceId) { java.util.concurrent.Semaphore(UPDATES_PER_SOURCE, true) }
        sem.acquire()
        try {
            // At least 250 ms between the starts of two requests to the same site.
            synchronized(sourceSpacingLocks.computeIfAbsent(sourceId) { Any() }) {
                val prev = sourceLastUpdateMs[sourceId] ?: 0L
                val waitMs = 250L - (System.currentTimeMillis() - prev)
                if (waitMs > 0L) {
                    try { Thread.sleep(waitMs) } catch (_: InterruptedException) {}
                }
                sourceLastUpdateMs[sourceId] = System.currentTimeMillis()
            }
            return block()
        } finally {
            sem.release()
        }
    }

    private fun <T> withSourcePagePermit(sourceId: Long, block: () -> T): T {
        val sem = sourcePagePermits.computeIfAbsent(sourceId) { java.util.concurrent.Semaphore(3, true) }
        return ExtensionCalls.pagePermit(sem) { block() }
    }

    private fun fetchAnimeFeed(sourceId: Long, la: LoadedAnime, feedKind: Int, query: String, page: Int, filtersJson: String): Triple<String, Boolean, String> {
        return try {
            val ap = kotlinx.coroutines.runBlocking {
                kotlinx.coroutines.withTimeout(30_000L) {
                    when (feedKind) {
                        0 -> la.source.getPopularAnime(page)
                        1 -> la.source.getLatestUpdates(page)
                        else -> {
                            val filters = la.source.getFilterList()
                            if (filtersJson.isNotEmpty()) SourceFilters.animeApply(filters, filtersJson)
                            la.source.getSearchAnime(page, query, filters)
                        }
                    }
                }
            }
            val arr = JSONArray()
            for (a in ap.animes) arr.put(animeToJson(sourceId, a))
            Triple(arr.toString(), ap.hasNextPage, "")
        } catch (t: Throwable) {
            Log.e(TAG, "fetchAnimeFeed($sourceId) failed", t)
            Triple("[]", false, friendlyError(t))
        }
    }

    private fun fetchAnimeDetails(sourceId: Long, la: LoadedAnime, url: String, title: String = ""): Pair<String, String> =
        withSourceUpdatePermit(sourceId) {
            synchronized(mangaLock(sourceId, url)) {
                try {
                    val details = kotlinx.coroutines.runBlocking {
                        kotlinx.coroutines.withTimeout(30_000L) { ExtensionCalls.animeDetails(la.source, url, title = title) }
                    }
                    Pair(animeToJson(sourceId, details).toString(), "")
                } catch (t: Throwable) {
                    Log.e(TAG, "fetchAnimeDetails($sourceId) failed", t)
                    Pair("{}", friendlyError(t))
                }
            }
        }

    private fun fetchEpisodes(sourceId: Long, la: LoadedAnime, url: String, title: String = "", ticket: Long, background: Boolean): Pair<String, String> =
        guarded(sourceId, ticket, background, "fetchEpisodes", "[]") {
            synchronized(mangaLock(sourceId, url)) {
                val req = SAnime.create().apply { MemoUrl.decode(url).let { (u, m) -> this.url = u; this.memo = m }; this.title = title }
                val list = kotlinx.coroutines.runBlocking {
                    kotlinx.coroutines.withTimeout(30_000L) { la.source.getEpisodeList(req) }
                }
                val arr = JSONArray()
                for (e in list) arr.put(episodeToJson(e))
                arr.toString()
            }
        }

    /**
     * One title's check, under the update rules ([UpdateGuard]): one request at a time per site,
     * a few sites at once, a retry when the connection fails, and a pause for a site that keeps failing.
     */
    private fun guarded(sourceId: Long, ticket: Long, background: Boolean, what: String, empty: String, task: () -> String): Pair<String, String> =
        try {
            Pair(guard.run(sourceId, ticket, useBreaker = background, task = task), "")
        } catch (t: Throwable) {
            if (t !is UpdateStoppedException) Log.e(TAG, "$what($sourceId) failed", t)
            Pair(empty, friendlyError(t))
        }

    /** The next title queued for a check; [stopUpdates] drops the ones queued before it. */
    fun updateTicket(): Long = guard.ticket()

    fun stopUpdates() = guard.stop()

    fun resetUpdateBreakers() = guard.resetBreakers()

    private val guard = UpdateGuard(
        perSite = UPDATES_PER_SOURCE,
        overall = UPDATES_OVERALL,
        online = {
            val cm = context.getSystemService(Context.CONNECTIVITY_SERVICE) as? android.net.ConnectivityManager
            val caps = cm?.activeNetwork?.let { cm.getNetworkCapabilities(it) }
            // Only "no network at all" counts: a network that merely fails the phone's own internet check may still work.
            caps?.hasCapability(android.net.NetworkCapabilities.NET_CAPABILITY_INTERNET) == true
        },
    )

    /** Videos handed out by [fetchVideos], by token, so a later resolve uses the same objects. */
    private val videoCache = ConcurrentHashMap<String, Video>()
    private val lazyHosters = ConcurrentHashMap<String, Pair<Long, Hoster>>()

    /**
     * The servers ("hosters") and videos an anime extension offers for one episode, as JSON:
     * `[{"name","lazy","token","videos":[video…]}]`. Older extensions that only list videos
     * come back as one server named "". Lazy servers have no videos until [loadHoster].
     */
    fun fetchVideos(sourceId: Long, episodeUrl: String, tag: String = ""): Pair<String, String> {
        if (tio.owns(sourceId)) return tio.videos(sourceId, episodeUrl)
        val la = animeSources[sourceId] ?: return Pair("[]", "Source not found")
        return try {
            val ep = SEpisode.create().apply { MemoUrl.decode(episodeUrl).let { (u, m) -> url = u; memo = m }; name = "" }
            val src = la.source
            val hosters: List<Hoster> = kotlinx.coroutines.runBlocking {
                try {
                    val h = src.getHosterList(ep)
                    if (src is AnimeHttpSource) with(src) { h.sortHosters() } else h
                } catch (first: Throwable) {
                    val vids = try {
                        src.getVideoList(ep)
                    } catch (second: Throwable) {
                        throw if (second is UnsupportedOperationException) first else second
                    }
                    val sorted = if (src is AnimeHttpSource) with(src) { vids.sortVideos() } else vids
                    sorted.toHosterList()
                }
            }
            // The player's handles (digits after the source) and a download's (its tag) are kept apart.
            videoCache.keys.removeIf { k ->
                val rest = k.removePrefix("$sourceId|")
                rest != k && if (tag.isEmpty()) rest.firstOrNull()?.isDigit() == true else rest.startsWith(tag)
            }
            val arr = JSONArray()
            hosters.forEachIndexed { hi, h ->
                val hTok = "$sourceId|$tag$hi"
                val videos = h.videoList ?: if (h.lazy) null else try {
                    kotlinx.coroutines.runBlocking { src.getVideoList(h) }
                        .let { if (src is AnimeHttpSource) with(src) { it.sortVideos() } else it }
                } catch (t: Throwable) {
                    Log.w(TAG, "Server ${h.hosterName} failed: ${t.message}")
                    emptyList()
                }
                if (videos == null) lazyHosters[hTok] = Pair(sourceId, h)
                arr.put(JSONObject().apply {
                    put("name", if (h.hosterName == Hoster.NO_HOSTER_LIST) "" else h.hosterName)
                    put("lazy", videos == null)
                    put("token", hTok)
                    put("videos", videosJson(hTok, videos ?: emptyList()))
                })
            }
            Pair(arr.toString(), "")
        } catch (t: Throwable) {
            Log.e(TAG, "fetchVideos($sourceId) failed", t)
            Pair("[]", friendlyError(t))
        }
    }

    /** Loads the videos of a server that was listed as lazy. */
    fun loadHoster(token: String): Pair<String, String> {
        if (tio.ownsToken(token)) return tio.loadHoster(token)
        val (sourceId, h) = lazyHosters[token] ?: return Pair("[]", "Server not found")
        val src = animeSources[sourceId]?.source ?: return Pair("[]", "Source not found")
        return try {
            val vids = kotlinx.coroutines.runBlocking { src.getVideoList(h) }
                .let { if (src is AnimeHttpSource) with(src) { it.sortVideos() } else it }
            Pair(videosJson(token, vids).toString(), "")
        } catch (t: Throwable) {
            Log.e(TAG, "loadHoster failed", t)
            Pair("[]", friendlyError(t))
        }
    }

    private fun videosJson(hTok: String, videos: List<Video>): JSONArray {
        val arr = JSONArray()
        videos.forEachIndexed { vi, v ->
            val tok = "$hTok|$vi"
            videoCache[tok] = v
            arr.put(videoJson(v).put("token", tok))
        }
        return arr
    }

    private fun videoJson(v: Video): JSONObject = JSONObject().apply {
        put("title", v.videoTitle)
        put("url", v.videoUrl.takeUnless { it == "null" } ?: "")
        put("resolution", v.resolution ?: 0)
        put("bitrate", v.bitrate ?: 0)
        put("preferred", v.preferred)
        put("initialized", v.initialized)
        put("headers", JSONObject().apply { v.headers?.forEach { (k, value) -> put(k, value) } })
        put("subtitles", JSONArray().apply { v.subtitleTracks.forEach { put(JSONObject().put("url", it.url).put("lang", it.lang)) } })
        put("audio", JSONArray().apply { v.audioTracks.forEach { put(JSONObject().put("url", it.url).put("lang", it.lang)) } })
    }

    /**
     * Makes a listed video playable: runs the extension's resolveVideo (or the older
     * getVideoUrl) when it has no address yet, then adds the cookies the shared cookie
     * store holds for that address. Returns the video JSON with a real "url".
     */
    fun resolveVideo(token: String): Pair<String, String> {
        if (tio.ownsToken(token)) return tio.resolve(token)
        val v = videoCache[token] ?: return Pair("{}", "Video expired, open the episode again")
        val sourceId = token.substringBefore('|').toLongOrNull() ?: return Pair("{}", "Bad video")
        val src = animeSources[sourceId]?.source as? AnimeHttpSource ?: return Pair("{}", "Source not found")
        return try {
            var out: Video = v
            if (!v.initialized || v.videoUrl.isBlank() || v.videoUrl == "null") {
                out = kotlinx.coroutines.runBlocking { src.resolveVideo(v) } ?: v
            }
            if (out.videoUrl.isBlank() || out.videoUrl == "null") {
                @Suppress("DEPRECATION")
                val u = kotlinx.coroutines.runBlocking { src.getVideoUrl(out) }
                out = out.copy(videoUrl = u)
            }
            if (out.videoUrl.isBlank() || out.videoUrl == "null") return Pair("{}", "The server gave no video address")
            videoCache[token] = out
            val json = videoJson(out).put("token", token)
            val headers = json.getJSONObject("headers")
            val hasUa = headers.keys().asSequence().any { it.equals("User-Agent", true) }
            if (!hasUa) headers.put("User-Agent", src.headers["User-Agent"] ?: network.defaultUserAgentProvider())
            val cookie = android.webkit.CookieManager.getInstance().getCookie(out.videoUrl)
            val hasCookie = headers.keys().asSequence().any { it.equals("Cookie", true) }
            if (!cookie.isNullOrBlank() && !hasCookie) headers.put("Cookie", cookie)
            Pair(json.toString(), "")
        } catch (t: Throwable) {
            Log.e(TAG, "resolveVideo failed", t)
            Pair("{}", friendlyError(t))
        }
    }

    fun fetchMangaDetails(sourceId: Long, mangaUrl: String, mangaTitle: String = ""): Pair<String, String> {
        if (tio.owns(sourceId)) return tio.details(sourceId, mangaUrl)
        animeSources[sourceId]?.let { return fetchAnimeDetails(sourceId, it, mangaUrl, mangaTitle) }
        val loaded = resolveSource(sourceId) ?: return Pair("{}", "Source not found")
        return synchronized(mangaLock(sourceId, mangaUrl)) {
            try {
                val upd = foregroundUpdates.getOrFetch(sourceId, mangaUrl, forDetails = true) { both ->
                    kotlinx.coroutines.runBlocking(kotlinx.coroutines.Dispatchers.IO) {
                        ExtensionCalls.mangaUpdate(
                            loaded.source,
                            mangaUrl,
                            title = mangaTitle,
                            fetchDetails = true,
                            fetchChapters = both,
                        )
                    }
                }
                Pair(mangaToJson(sourceId, upd.manga).toString(), "")
            } catch (t: Throwable) {
                Log.e(TAG, "fetchMangaDetails($sourceId) failed", t)
                Pair("{}", friendlyError(t))
            }
        }
    }

    fun fetchChapters(sourceId: Long, mangaUrl: String, mangaTitle: String = "", ticket: Long = Long.MAX_VALUE, background: Boolean = false): Pair<String, String> {
        if (tio.owns(sourceId)) return tio.chapters(sourceId, mangaUrl)
        animeSources[sourceId]?.let { return fetchEpisodes(sourceId, it, mangaUrl, mangaTitle, ticket, background) }
        val loaded = resolveSource(sourceId) ?: return Pair("[]", "Source not found")
        if (!background) {
            return synchronized(mangaLock(sourceId, mangaUrl)) {
                try {
                    val upd = foregroundUpdates.getOrFetch(sourceId, mangaUrl, forDetails = false) { both ->
                        kotlinx.coroutines.runBlocking(kotlinx.coroutines.Dispatchers.IO) {
                            ExtensionCalls.mangaUpdate(
                                loaded.source,
                                mangaUrl,
                                title = mangaTitle,
                                fetchDetails = both,
                                fetchChapters = true,
                            )
                        }
                    }
                    val arr = JSONArray()
                    for (ch in upd.chapters) {
                        arr.put(chapterToJson(ch))
                    }
                    Pair(arr.toString(), "")
                } catch (t: Throwable) {
                    Log.e(TAG, "fetchChapters($sourceId) failed", t)
                    Pair("[]", friendlyError(t))
                }
            }
        }
        return guarded(sourceId, ticket, background, "fetchChapters", "[]") {
            synchronized(mangaLock(sourceId, mangaUrl)) {
                val req = SManga.create().apply {
                    MemoUrl.decode(mangaUrl).let { (u, m) -> url = u; memo = m }
                    title = mangaTitle
                }
                val list = kotlinx.coroutines.runBlocking(kotlinx.coroutines.Dispatchers.IO) {
                    kotlinx.coroutines.withTimeout(ExtensionCalls.BACKGROUND_UPDATE_TIMEOUT_MS) {
                        loaded.source.getMangaUpdate(req, emptyList(), fetchDetails = false, fetchChapters = true).chapters
                    }
                }
                val arr = JSONArray()
                for (ch in list) {
                    arr.put(chapterToJson(ch))
                }
                arr.toString()
            }
        }
    }

    fun fetchPageList(sourceId: Long, chapterUrl: String): Pair<String, String> {
        if (tio.owns(sourceId)) return Pair("[]", "This source has nothing to read.")
        val loaded = resolveSource(sourceId) ?: return Pair("[]", "Source not found")
        return try {
            val req = SChapter.create().apply {
                MemoUrl.decode(chapterUrl).let { (u, m) -> url = u; memo = m }
                name = ""
            }
            val pages = ExtensionCalls.pageOperation { loaded.source.getPageList(req) }
            val arr = JSONArray()
            for (p in pages) {
                arr.put(JSONObject().apply {
                    put("index", p.index)
                    put("url", p.url)
                    put("image_url", p.imageUrl ?: "")
                })
            }
            Pair(arr.toString(), "")
        } catch (t: Throwable) {
            Log.e(TAG, "fetchPageList($sourceId) failed", t)
            Pair("[]", friendlyError(t))
        }
    }

    /**
     * Fetches a page image through the extension's own HttpSource client (preserving custom headers,
     * Referer, Cloudflare cookies, and any tile-descrambling OkHttp interceptor!) and decodes to RGBA8.
     */
    fun fetchPageImageRgba(
        sourceId: Long,
        pageIndex: Int,
        pageUrl: String,
        imageUrl: String,
        onProgress: ((Int) -> Unit)? = null,
        onError: ((String) -> Unit)? = null,
    ): Triple<Int, Int, ByteArray>? {
        val loaded = resolveSource(sourceId)
        val http = loaded?.source as? HttpSource
        return try {
            withSourcePagePermit(sourceId) {
                ExtensionCalls.pageOperation {
                    val p = Page(pageIndex, pageUrl, imageUrl.ifEmpty { null })
                    if (p.imageUrl.isNullOrEmpty() && http != null) p.imageUrl = http.getImageUrl(p)
                    val address = p.imageUrl?.takeIf { it.isNotEmpty() }
                        ?: throw IllegalStateException("The page has no image address")
                    val cacheFile = if (address.startsWith("http")) {
                        File(pageCacheDir(), DiskImageCache.pageCacheName(sourceId, address))
                    } else {
                        null
                    }
                    val cachedBytes = cacheFile?.let { DiskImageCache.readHit(it) }
                    if (cachedBytes != null) {
                        val decoded = kotlinx.coroutines.runInterruptible(kotlinx.coroutines.Dispatchers.IO) {
                            decodePageToRgba(cachedBytes)
                        }
                        if (decoded != null) {
                            onProgress?.invoke(100)
                            return@pageOperation decoded
                        }
                        cacheFile.delete()
                    }
                    val lanBytes = if (address.startsWith("http")) {
                        MainActivity.fetchLanCachePage(sourceId, address)
                    } else {
                        null
                    }
                    val bytes = lanBytes ?: downloadPageBytes(http, p, address, onProgress)
                    val decoded = kotlinx.coroutines.runInterruptible(kotlinx.coroutines.Dispatchers.IO) {
                        decodePageToRgba(bytes)
                    } ?: throw IllegalStateException("The image couldn't be decoded")
                    if (cacheFile != null) {
                        // Return decoded RGBA immediately; optimize, write, and throttled-trim off the display path.
                        val cacheDirs = listOf(pageCacheDir(), coverCacheDir())
                        pageCacheWriter.execute {
                            runCatching {
                                val toStore = optimizePageBytes(bytes)
                                if (DiskImageCache.writeAtomic(cacheFile, toStore)) {
                                    DiskImageCache.trimPoolThrottled(cacheDirs, toStore.size.toLong())
                                }
                            }
                        }
                    }
                    decoded
                }
            }
        } catch (t: Throwable) {
            onError?.invoke(friendlyError(t).ifEmpty { "Couldn't load this page" })
            null
        }
    }

    /** Returns raw page image bytes for saving (supports `file://`, `cbz://`, cache, and network). */
    fun fetchPageImageBytes(
        sourceId: Long,
        pageIndex: Int,
        pageUrl: String,
        imageUrl: String,
    ): Pair<ByteArray?, String> {
        return try {
            if (imageUrl.startsWith("file://")) {
                val path = imageUrl.removePrefix("file://")
                return Pair(File(path).readBytes(), "")
            }
            if (imageUrl.startsWith("cbz://")) {
                val rest = imageUrl.removePrefix("cbz://")
                val sep = rest.indexOf('#')
                if (sep <= 0 || sep + 1 >= rest.length) {
                    return Pair(null, "Invalid archive page path")
                }
                val zipPath = rest.substring(0, sep)
                val entryName = rest.substring(sep + 1)
                java.util.zip.ZipFile(zipPath).use { zf ->
                    val entry = zf.getEntry(entryName)
                        ?: return Pair(null, "Page not found in archive")
                    return Pair(zf.getInputStream(entry).use { it.readBytes() }, "")
                }
            }
            val loaded = resolveSource(sourceId)
            val http = loaded?.source as? HttpSource
            val bytes = withSourcePagePermit(sourceId) {
                ExtensionCalls.pageOperation {
                    val p = Page(pageIndex, pageUrl, imageUrl.ifEmpty { null })
                    if (p.imageUrl.isNullOrEmpty() && http != null) p.imageUrl = http.getImageUrl(p)
                    val address = p.imageUrl?.takeIf { it.isNotEmpty() }
                        ?: throw IllegalStateException("The page has no image address")
                    val cacheFile = if (address.startsWith("http")) {
                        File(pageCacheDir(), DiskImageCache.pageCacheName(sourceId, address))
                    } else {
                        null
                    }
                    cacheFile?.let { DiskImageCache.readHit(it) } ?: downloadPageBytes(http, p, address, null)
                }
            }
            Pair(bytes, "")
        } catch (t: Throwable) {
            Pair(null, friendlyError(t).ifEmpty { "Couldn't save page" })
        }
    }

    private suspend fun pageBytes(http: HttpSource?, page: Page, onProgress: ((Int) -> Unit)?): ByteArray {
        if (page.imageUrl.isNullOrEmpty() && http != null) page.imageUrl = http.getImageUrl(page)
        val address = page.imageUrl?.takeIf { it.isNotEmpty() }
            ?: throw IllegalStateException("The page has no image address")
        return downloadPageBytes(http, page, address, onProgress)
    }

    private suspend fun downloadPageBytes(
        http: HttpSource?,
        page: Page,
        address: String,
        onProgress: ((Int) -> Unit)?,
    ): ByteArray {
        val response = if (http != null) http.getImage(page) else {
            network.client.newCall(Request.Builder().url(address).build()).awaitSuccess()
        }
        return response.use { resp ->
            if (!resp.isSuccessful) throw RuntimeException("The site answered HTTP ${resp.code}")
            kotlinx.coroutines.runInterruptible(kotlinx.coroutines.Dispatchers.IO) {
                readWithProgress(resp.body, onProgress)
            }
        }
    }

    private fun coverPersistentDir(): File = File(context.filesDir, "covers").apply { mkdirs() }

    private fun coverCacheDir(): File = File(context.cacheDir, "covers").apply { mkdirs() }

    private fun pageCacheDir(): File = File(context.cacheDir, "pages").apply { mkdirs() }

    private fun downloadsRootDir(): File = File(context.filesDir, "downloads").apply { mkdirs() }

    fun downloadsRoot(): File = downloadsRootDir()

    fun clearAllDownloads() {
        downloadsRootDir().deleteRecursively()
    }

    /**
     * Downloads every page of a chapter through the extension's own HttpSource client into
     * `filesDir/downloads/s{sourceId}/m{mangaId}/c{chapterId}/0000.{jpg,png,webp}` atomically.
     */
    fun downloadChapter(
        sourceId: Long,
        mangaId: Long,
        chapterId: Long,
        chapterUrl: String,
        isCancelled: () -> Boolean = { false },
        onProgress: (Int, Int) -> Unit,
    ): Pair<String, String> {
        val loaded = resolveSource(sourceId) ?: return Pair("", "Source not found")
        val http = loaded.source as? HttpSource
        val finalDir = File(downloadsRootDir(), "s$sourceId/m$mangaId/c$chapterId")
        val parent = finalDir.parentFile ?: downloadsRootDir()
        parent.mkdirs()
        val partDir = File(parent, "c${chapterId}.part")
        return try {
            partDir.deleteRecursively()
            partDir.mkdirs()

            val req = SChapter.create().apply {
                MemoUrl.decode(chapterUrl).let { (u, m) -> url = u; memo = m }
                name = ""
            }
            val pages = ExtensionCalls.pageOperation { loaded.source.getPageList(req) }
            if (pages.isEmpty()) {
                partDir.deleteRecursively()
                return Pair("", "No pages returned")
            }
            onProgress(0, pages.size)

            for ((idx, page) in pages.withIndex()) {
                if (isCancelled()) throw DownloadCancelled()
                val p = Page(idx, page.url, page.imageUrl)
                val rawBytes = withSourcePagePermit(sourceId) {
                    ExtensionCalls.pageOperation { pageBytes(http, p, null) }
                }

                val ext = detectImageExt(rawBytes)
                val (outBytes, outExt) = if (ext != null) {
                    rawBytes to ext
                } else {
                    val bmp = BitmapFactory.decodeByteArray(rawBytes, 0, rawBytes.size)
                        ?: throw RuntimeException("Unsupported image on page ${idx + 1}")
                    val baos = java.io.ByteArrayOutputStream()
                    bmp.compress(Bitmap.CompressFormat.JPEG, 92, baos)
                    bmp.recycle()
                    baos.toByteArray() to "jpg"
                }

                val outFile = File(partDir, String.format(java.util.Locale.US, "%04d.%s", idx, outExt))
                outFile.writeBytes(outBytes)
                onProgress(idx + 1, pages.size)
            }

            if (finalDir.exists()) finalDir.deleteRecursively()
            if (!partDir.renameTo(finalDir)) {
                partDir.copyRecursively(finalDir, overwrite = true)
                partDir.deleteRecursively()
            }
            Pair(finalDir.absolutePath, "")
        } catch (t: Throwable) {
            partDir.deleteRecursively()
            Log.e(TAG, "downloadChapter($sourceId, ch=$chapterId) failed", t)
            Pair("", friendlyError(t))
        }
    }

    private fun detectImageExt(bytes: ByteArray): String? {
        if (bytes.size >= 3 && bytes[0] == 0xFF.toByte() && bytes[1] == 0xD8.toByte() && bytes[2] == 0xFF.toByte()) {
            return "jpg"
        }
        if (bytes.size >= 4 && bytes[0] == 0x89.toByte() && bytes[1] == 0x50.toByte() && bytes[2] == 0x4E.toByte() && bytes[3] == 0x47.toByte()) {
            return "png"
        }
        if (bytes.size >= 12 &&
            bytes[0] == 0x52.toByte() && bytes[1] == 0x49.toByte() && bytes[2] == 0x46.toByte() && bytes[3] == 0x46.toByte() &&
            bytes[8] == 0x57.toByte() && bytes[9] == 0x45.toByte() && bytes[10] == 0x42.toByte() && bytes[11] == 0x50.toByte()
        ) {
            return "webp"
        }
        return null
    }

    fun clearCoverCache() {
        coverCacheDir().listFiles()?.forEach { it.delete() }
        coverPersistentDir().listFiles()?.forEach { it.delete() }
        pageCacheDir().listFiles()?.forEach { it.delete() }
    }

    fun trimCachePool() {
        DiskImageCache.trimPool(listOf(pageCacheDir(), coverCacheDir()))
    }

    /** Reads a response body, reporting whole-percent progress when the size is known. */
    private fun readWithProgress(body: okhttp3.ResponseBody, onProgress: ((Int) -> Unit)?): ByteArray {
        val total = body.contentLength()
        if (onProgress == null || total <= 0) return body.bytes()
        val out = java.io.ByteArrayOutputStream(total.toInt().coerceAtMost(64 shl 20))
        val buf = ByteArray(64 * 1024)
        var read = 0L
        var lastPct = -1
        body.byteStream().use { input ->
            while (true) {
                val n = input.read(buf)
                if (n < 0) break
                out.write(buf, 0, n)
                read += n
                val pct = (read * 100 / total).toInt().coerceIn(0, 100)
                if (pct >= lastPct + 5) {
                    lastPct = pct
                    onProgress(pct)
                }
            }
        }
        return out.toByteArray()
    }

    fun fetchCoverRgba(sourceId: Long, coverKey: String, coverUrl: String, prefetchOnly: Boolean = false): Triple<Int, Int, ByteArray>? {
        if (coverUrl.isBlank()) return null
        val isBanner = coverKey.startsWith("meta_banw:")
        val persistent = coverKey.startsWith("cov:")
        val primaryDir = if (persistent) coverPersistentDir() else coverCacheDir()
        val cacheUrl = if (isBanner) "banw:$coverUrl" else coverUrl
        val urlName = DiskImageCache.coverUrlName(cacheUrl)
        val file = File(primaryDir, urlName)
        val legacyDirFile = File(coverCacheDir(), urlName)
        val oldHashFile = if (isBanner) null else File(coverCacheDir(), DiskImageCache.legacyCoverName(coverUrl))
        val keyFile = if (persistent) File(coverPersistentDir(), DiskImageCache.coverKeyName(coverKey)) else null
        if (prefetchOnly && ((file.isFile && file.length() > 0L) || (keyFile != null && keyFile.isFile && keyFile.length() > 0L))) {
            return Triple(1, 1, ByteArray(0))
        }
        val http = resolveSource(sourceId)?.source as? HttpSource
        val animeHttp = animeSources[sourceId]?.source as? AnimeHttpSource
        return try {
            val targetAspect = if (isBanner) 3.0f else (1f / 1.48f)
            val primaryHit = DiskImageCache.readHit(file, pinned = persistent)
            val legacyHit = if (primaryHit == null) {
                (if (persistent) DiskImageCache.readHit(legacyDirFile, pinned = true) else null)
                    ?: oldHashFile?.let { DiskImageCache.readHit(it, pinned = persistent) }
            } else {
                null
            }
            val lanHit = if (primaryHit == null && legacyHit == null) {
                MainActivity.fetchLanCacheCover(cacheUrl, coverKey)
            } else {
                null
            }
            val cached = primaryHit ?: legacyHit ?: lanHit
            if (cached != null) {
                val decoded = decodeAndCacheCover192(
                    cached,
                    file,
                    keyFile,
                    fresh = legacyHit != null || lanHit != null,
                    targetAspect = targetAspect,
                )
                if (decoded != null) {
                    if (legacyHit == null && lanHit == null && keyFile != null && !keyFile.isFile) {
                        DiskImageCache.writeAtomic(keyFile, cached)
                    }
                    if (!persistent && lanHit != null) {
                        DiskImageCache.trimPoolThrottled(listOf(pageCacheDir(), coverCacheDir()), cached.size.toLong())
                    }
                    return decoded
                }
            }

            val downloaded = if (coverUrl.startsWith("http")) {
                val reqBuilder = Request.Builder().url(coverUrl)
                if (http != null) {
                    reqBuilder.headers(http.headers)
                } else if (animeHttp != null) {
                    reqBuilder.headers(animeHttp.headers)
                }
                reqBuilder.header(eu.kanade.tachiyomi.network.interceptor.CloudflareInterceptor.NO_WEBVIEW_HEADER, "1")
                val client = http?.client ?: animeHttp?.client ?: network.client
                runCatching {
                    client.newCall(reqBuilder.build()).execute().use { resp ->
                        if (resp.isSuccessful) resp.body.bytes() else null
                    }
                }.getOrNull()
            } else {
                null
            }
            if (downloaded != null) {
                val decoded = decodeAndCacheCover192(downloaded, file, keyFile, fresh = true, targetAspect = targetAspect)
                if (decoded != null) return decoded
            }
            val lateLan = MainActivity.fetchLanCacheCover(cacheUrl, coverKey)
            if (lateLan != null) {
                val decoded = decodeAndCacheCover192(lateLan, file, keyFile, fresh = true, targetAspect = targetAspect)
                if (decoded != null) {
                    if (!persistent) {
                        DiskImageCache.trimPoolThrottled(listOf(pageCacheDir(), coverCacheDir()), lateLan.size.toLong())
                    }
                    return decoded
                }
            }
            val fallback = keyFile?.let { DiskImageCache.readHit(it) } ?: return null
            decodeAndCacheCover192(fallback, file, null, fresh = false, targetAspect = targetAspect)
        } catch (t: Throwable) {
            Log.w(TAG, "fetchCoverRgba failed ($coverUrl): ${t.message}")
            null
        }
    }

    /**
     * A small text file, or null when it can't be had (used for a list's `repo.json`).
     */
    fun fetchText(url: String): String? = try {
        network.client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
            if (resp.isSuccessful) resp.body.string() else null
        }
    } catch (e: Throwable) {
        null
    }

    /**
     * Fetches a Mihon / Keiyoushi extension repository (`index.pb` gzip-protobuf or legacy `index.min.json`).
     * If `index.min.json` only returns the Keiyoushi "Outdated App" stub, automatically falls back to `index.pb`.
     */
    fun fetchRepoIndex(repoUrl: String): Pair<String, String> {
        return try {
            val clean = repoUrl.trim().trimEnd('/')
            val initialUrl = when {
                clean.endsWith(".pb") || clean.endsWith(".json") -> clean
                else -> "$clean/index.pb"
            }
            val baseUrl = initialUrl.substringBeforeLast('/')

            fun download(url: String): ByteArray {
                return network.client.newCall(Request.Builder().url(url).build()).execute().use { resp ->
                    if (!resp.isSuccessful) throw RuntimeException("HTTP ${resp.code}")
                    resp.body.bytes()
                }
            }

            var bytes = try {
                download(initialUrl)
            } catch (e: Throwable) {
                if (initialUrl.endsWith("/index.pb")) {
                    try {
                        download("$baseUrl/index.min.json")
                    } catch (minErr: Throwable) {
                        val fallbackJson = runCatching { download("$baseUrl/index.json") }.getOrNull()
                        if (fallbackJson != null && isConvertedRepoJson(String(fallbackJson, Charsets.UTF_8))) {
                            return Pair("[]", REPO_INCOMPATIBLE_MARKER)
                        }
                        throw minErr
                    }
                } else {
                    throw e
                }
            }

            // Gzip magic 0x1F 0x8B or `.pb` -> Mihon 0.20.1+ protobuf index
            val isPb = initialUrl.endsWith(".pb") || (bytes.size >= 2 && bytes[0] == 0x1F.toByte() && bytes[1] == 0x8B.toByte())
            if (isPb) {
                val out = parseIndexPb(bytes, baseUrl)
                Log.i(TAG, "Parsed index.pb: ${out.length()} extensions from $initialUrl")
                return Pair(out.toString(), "")
            }

            // Legacy JSON index — mark converted Wasm/JS repos incompatible cleanly and auto-upgrade Keiyoushi's stub.
            val raw = String(bytes, Charsets.UTF_8)
            if (isConvertedRepoJson(raw)) {
                return Pair("[]", REPO_INCOMPATIBLE_MARKER)
            }
            val arr = JSONArray(raw)
            if (arr.length() <= 3 && raw.contains("Outdated App", ignoreCase = true)) {
                val pbUrl = "$baseUrl/index.pb"
                Log.i(TAG, "Detected legacy index.min.json stub, auto-upgrading to $pbUrl")
                bytes = download(pbUrl)
                val out = parseIndexPb(bytes, baseUrl)
                Log.i(TAG, "Parsed upgraded index.pb: ${out.length()} extensions")
                return Pair(out.toString(), "")
            }

            val out = parseRepoJsonArray(arr, baseUrl, installedVersions)
            if (out.length() == 0 && arrayHasConvertedModuleEntries(arr)) {
                return Pair("[]", REPO_INCOMPATIBLE_MARKER)
            }
            Pair(out.toString(), "")
        } catch (t: Throwable) {
            Log.e(TAG, "fetchRepoIndex failed", t)
            Pair("[]", friendlyError(t))
        }
    }

    /**
     * Native wire-format decoder for Mihon 0.20.1+ gzip-compressed `index.pb`.
     * Top-level field 101 holds repeated field 1 (Extension):
     *   1: name, 2: pkg, 3: downloads{1: apkUrl, 2: iconUrl}, 5: code, 6: version,
     *   7: rating (1=safe, 2=suggestive, 3=nsfw), 8: repeated source{3: lang}
     */
    private fun parseIndexPb(rawBytes: ByteArray, baseUrl: String): JSONArray {
        val data = if (rawBytes.size >= 2 && rawBytes[0] == 0x1F.toByte() && rawBytes[1] == 0x8B.toByte()) {
            java.util.zip.GZIPInputStream(java.io.ByteArrayInputStream(rawBytes)).use { it.readBytes() }
        } else {
            rawBytes
        }
        val out = JSONArray()

        fun forEachField(buf: ByteArray, start: Int, end: Int, onField: (Int, Int, Long, Int, Int) -> Unit) {
            var i = start
            while (i < end) {
                var tag = 0L
                var shift = 0
                while (i < end) {
                    val b = buf[i++].toInt() and 0xFF
                    tag = tag or ((b and 0x7F).toLong() shl shift)
                    if ((b and 0x80) == 0) break
                    shift += 7
                }
                val fn = (tag ushr 3).toInt()
                val wt = (tag and 7L).toInt()
                when (wt) {
                    0 -> {
                        var v = 0L
                        var s = 0
                        while (i < end) {
                            val b = buf[i++].toInt() and 0xFF
                            v = v or ((b and 0x7F).toLong() shl s)
                            if ((b and 0x80) == 0) break
                            s += 7
                        }
                        onField(fn, wt, v, 0, 0)
                    }
                    1 -> {
                        if (i + 8 > end) return
                        onField(fn, wt, 0L, i, i + 8)
                        i += 8
                    }
                    2 -> {
                        var len = 0
                        var s = 0
                        while (i < end) {
                            val b = buf[i++].toInt() and 0xFF
                            len = len or ((b and 0x7F) shl s)
                            if ((b and 0x80) == 0) break
                            s += 7
                        }
                        val next = (i + len).coerceAtMost(end)
                        onField(fn, wt, 0L, i, next)
                        i = next
                    }
                    5 -> {
                        if (i + 4 > end) return
                        onField(fn, wt, 0L, i, i + 4)
                        i += 4
                    }
                    else -> return
                }
            }
        }

        forEachField(data, 0, data.size) { topFn, topWt, _, topS, topE ->
            if (topFn == 101 && topWt == 2) {
                forEachField(data, topS, topE) { listFn, listWt, _, extS, extE ->
                    if (listFn == 1 && listWt == 2) {
                        var name = ""
                        var pkg = ""
                        var apkUrl = ""
                        var code = 0L
                        var version = ""
                        var rating = 1L
                        val langs = LinkedHashSet<String>()
                        val sourceIds = JSONArray()

                        forEachField(data, extS, extE) { fn, wt, v, s, e ->
                            when (fn) {
                                1 -> if (wt == 2) name = String(data, s, e - s, Charsets.UTF_8)
                                2 -> if (wt == 2) pkg = String(data, s, e - s, Charsets.UTF_8)
                                3 -> if (wt == 2) {
                                    forEachField(data, s, e) { dfn, dwt, _, ds, de ->
                                        if (dfn == 1 && dwt == 2) {
                                            apkUrl = String(data, ds, de - ds, Charsets.UTF_8)
                                        }
                                    }
                                }
                                5 -> if (wt == 0) code = v
                                6 -> if (wt == 2) version = String(data, s, e - s, Charsets.UTF_8)
                                7 -> if (wt == 0) rating = v
                                8 -> if (wt == 2) {
                                    forEachField(data, s, e) { sfn, swt, sv, ss, se ->
                                        if (sfn == 1 && swt == 0 && sv != 0L) {
                                            sourceIds.put(sv)
                                        } else if (sfn == 3 && swt == 2) {
                                            langs.add(String(data, ss, se - ss, Charsets.UTF_8))
                                        }
                                    }
                                }
                            }
                        }

                        if (pkg.isNotEmpty() && apkUrl.isNotEmpty()) {
                            val primaryLang = when {
                                langs.isEmpty() -> "all"
                                langs.size == 1 -> langs.first()
                                langs.contains("all") -> "all"
                                langs.contains("en") -> "en"
                                else -> langs.first()
                            }
                            out.put(JSONObject().apply {
                                put("name", name.removePrefix("Tachiyomi: ").removePrefix("Aniyomi: "))
                                put("pkg", pkg)
                                put("kind", if (pkg.contains(".animeextension.")) 1 else 0)
                                put("apk", apkUrl)
                                put("lang", primaryLang)
                                put("code", code)
                                put("version", version)
                                put("nsfw", if (rating >= 3L) 1 else 0)
                                put("repo_base_url", baseUrl)
                                put("installed_code", installedVersions[pkg] ?: 0L)
                                put("source_ids", sourceIds)
                            })
                        }
                    }
                }
            }
        }
        return out
    }

    /**
     * Downloads an extension APK directly as a private read-only `.ext` in `filesDir/exts/`
     * (no system package installer prompt needed!) and immediately reloads extensions.
     */
    /**
     * Downloads an extension next to the one in use, checks it is the extension
     * asked for, then swaps it in. A failed or junk download leaves the old one
     * working. Returns (ok, why it failed).
     */
    fun installPrivateExtension(apkUrl: String, pkgName: String): Pair<Boolean, String> {
        val safePkg = pkgName.replace(Regex("[^a-zA-Z0-9._-]"), "_")
        val part = File(privateExtDir(), "$safePkg.part")
        return try {
            val host = apkUrl.toHttpUrlOrNull()?.host ?: "the repo"
            network.client.newCall(Request.Builder().url(apkUrl).build()).execute().use { resp ->
                if (!resp.isSuccessful) return Pair(false, "HTTP ${resp.code} from $host")
                part.delete()
                part.outputStream().use { out -> resp.body.byteStream().copyTo(out) }
            }
            val flags = PackageManager.GET_CONFIGURATIONS or PackageManager.GET_META_DATA
            @Suppress("DEPRECATION")
            val pi = if (Build.VERSION.SDK_INT >= 33) {
                context.packageManager.getPackageArchiveInfo(part.absolutePath, PackageManager.PackageInfoFlags.of(flags.toLong()))
            } else {
                context.packageManager.getPackageArchiveInfo(part.absolutePath, flags)
            }
            if (pi == null || !isExtension(pi)) {
                part.delete()
                return Pair(false, "the download from $host is not an extension")
            }
            if (pi.packageName != pkgName) {
                part.delete()
                return Pair(false, "the download is ${pi.packageName}, not $pkgName")
            }
            // Write to a versioned path so an already-loaded DexClassLoader never loses its mmap'd DEX.
            val ver = versionCodeOf(pi)
            val baseTarget = File(privateExtDir(), "$safePkg-$ver$PRIVATE_EXT_SUFFIX")
            val activePath = synchronized(this) { packageCache[pkgName]?.apkPath }
            if (baseTarget.exists() && baseTarget.absolutePath == activePath) {
                // Already loaded at this exact version path; avoid mutating the mmap'd file.
                if (baseTarget.length() == part.length()) {
                    part.delete()
                    return Pair(true, ver.toString())
                }
            }
            val target = if (baseTarget.exists() && baseTarget.absolutePath == activePath) {
                File(privateExtDir(), "$safePkg-$ver-${System.nanoTime()}$PRIVATE_EXT_SUFFIX")
            } else {
                baseTarget
            }
            // Android 14+ requires dynamically loaded DEX files to be read-only
            part.setWritable(false, false)
            if (target.exists()) {
                target.setWritable(true, false)
                target.delete()
            }
            if (!part.renameTo(target)) {
                part.delete()
                return Pair(false, "could not write the extension file")
            }
            // On success the message is the version code of the file now in place.
            Pair(true, ver.toString())
        } catch (t: Throwable) {
            Log.e(TAG, "installPrivateExtension($pkgName) failed", t)
            part.delete()
            Pair(false, installError(t))
        }
    }

    /** True when what is installed now differs from what was loaded (a package removed or updated outside the app). */
    fun installedChanged(): Boolean {
        if (!loadedOnce) return false
        val now = collectCandidates().mapValues { versionCodeOf(it.value.first) }
        return now != fileVersions.toMap()
    }

    /** The loaded extensions' versions as {"package": code}. */
    @Synchronized
    fun installedVersionsJson(): String = JSONObject(installedVersions.toMap()).toString()

    /** The version code of the loaded copy of [pkg], or null when it is not loaded. */
    @Synchronized
    fun installedVersionOf(pkg: String): Long? = installedVersions[pkg]

    /** Why [pkg] is on disk but not loaded, for the words after an install. */
    @Synchronized
    fun notLoadedWhy(pkg: String): String = ExtLoad.notLoadedWhy(loadErrors[pkg])

    /**
     * Removes the private copy of an extension. An extension installed through Android itself
     * cannot be removed here: that is said plainly. Returns (ok, why it failed).
     */
    fun removePrivateExtension(pkgName: String): Pair<Boolean, String> {
        val safePkg = pkgName.replace(Regex("[^a-zA-Z0-9._-]"), "_")
        val extDir = privateExtDir()
        val matches = extDir.listFiles()?.filter {
            it.isFile && (it.name == "$safePkg$PRIVATE_EXT_SUFFIX" ||
                (it.name.startsWith("$safePkg-") && it.name.endsWith(PRIVATE_EXT_SUFFIX)))
        }.orEmpty()
        return try {
            if (matches.isEmpty()) {
                val system = runCatching { context.packageManager.getPackageInfo(pkgName, 0) }.isSuccess
                return if (system) Pair(false, "it was installed through Android, so remove it in Android's app settings")
                else Pair(false, "its file was not found")
            }
            for (f in matches) {
                f.setWritable(true, false)
                if (!f.delete()) return Pair(false, "the file is in use and could not be deleted")
            }
            File(extDir, "$safePkg.part").delete()
            Pair(true, "")
        } catch (t: Throwable) {
            Log.e(TAG, "removePrivateExtension($pkgName) failed", t)
            Pair(false, installError(t))
        }
    }

    /** A reason a person can read: never a bare number or an empty line. */
    private fun installError(t: Throwable): String {
        val msg = t.message?.trim().orEmpty()
        val kind = t.javaClass.simpleName
        return when {
            msg.contains("EACCES") || msg.contains("EPERM") -> "the app is not allowed to save the file"
            msg.contains("ENOSPC") -> "the phone has no room left for the file"
            msg.isEmpty() -> kind
            msg.none { it.isLetter() } -> "$kind $msg"
            else -> friendlyError(t)
        }
    }

    /**
     * Decodes a reader page at the size `fit_page` in manga-core picks: ordinary
     * pages fit in 2400 x 2400; long webtoon strips keep their width (up to 1440,
     * under 8 million pixels on mobile to match `crates/core/src/avif.rs`). Fitting a strip's height into 2400 left it a few
     * hundred pixels wide and blurry on screen.
     */
    private fun decodePageToRgba(bytes: ByteArray): Triple<Int, Int, ByteArray>? =
        decodeWithPhone(bytes) ?: decodeAvifWithApp(bytes)

    /** The phone's reader refused an AVIF page: the app's own decoder, scaled the same way. */
    private fun decodeAvifWithApp(bytes: ByteArray): Triple<Int, Int, ByteArray>? {
        val (w, h, rgba) = AvifPages.decode(bytes) ?: return null
        val (tw, th) = fitPage(w, h)
        if (tw == w && th == h) return Triple(w, h, rgba)
        val full = Bitmap.createBitmap(w, h, Bitmap.Config.ARGB_8888)
        full.copyPixelsFromBuffer(ByteBuffer.wrap(rgba))
        val scaled = Bitmap.createScaledBitmap(full, tw, th, true)
        if (scaled !== full) full.recycle()
        try {
            val buf = ByteBuffer.allocate(scaled.width * scaled.height * 4)
            scaled.copyPixelsToBuffer(buf)
            return Triple(scaled.width, scaled.height, buf.array())
        } finally {
            scaled.recycle()
        }
    }

    private fun decodeWithPhone(bytes: ByteArray): Triple<Int, Int, ByteArray>? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val rawW = bounds.outWidth
        val rawH = bounds.outHeight
        if (rawW <= 0 || rawH <= 0) return null
        val (tw, th) = fitPage(rawW, rawH)
        // Decode at the smallest power-of-two step still at least the target size, then scale exactly.
        var sample = 1
        while (rawW / (sample * 2) >= tw && rawH / (sample * 2) >= th) sample *= 2
        val opts = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        var bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return null
        try {
            if (bmp.config != Bitmap.Config.ARGB_8888) {
                bmp = bmp.copy(Bitmap.Config.ARGB_8888, false).also { bmp.recycle() }
            }
            if (bmp.width != tw || bmp.height != th) {
                val scaled = Bitmap.createScaledBitmap(bmp, tw, th, true)
                if (scaled !== bmp) bmp.recycle()
                bmp = scaled
            }
            val buf = ByteBuffer.allocate(bmp.width * bmp.height * 4)
            bmp.copyPixelsToBuffer(buf)
            val out = Triple(bmp.width, bmp.height, buf.array())
            return out
        } finally {
            bmp.recycle()
        }
    }

    /** Same rule as `fit_page` in crates/core/src/local.rs; keep the two in step. */
    private fun fitPage(w: Int, h: Int): Pair<Int, Int> {
        val wf = w.toDouble()
        val hf = h.toDouble()
        if (hf > 2.0 * wf) {
            val scale = minOf(1440.0 / wf, Math.sqrt(8_000_000.0 / (wf * hf)), 1.0)
            return Pair((wf * scale).toInt().coerceAtLeast(1), (hf * scale).toInt().coerceAtLeast(1))
        }
        val scale = minOf(2400.0 / maxOf(wf, hf), 1.0)
        return Pair(Math.round(wf * scale).toInt().coerceAtLeast(1), Math.round(hf * scale).toInt().coerceAtLeast(1))
    }

    private fun webpLossyFormat(): Bitmap.CompressFormat =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Bitmap.CompressFormat.WEBP_LOSSY
        } else {
            @Suppress("DEPRECATION")
            Bitmap.CompressFormat.WEBP
        }

    /** Re-encodes oversized raw PNG pages (>1.5 MiB) to WebP; passes compact JPEG/WebP/AVIF through untouched. */
    private fun optimizePageBytes(bytes: ByteArray): ByteArray {
        if (bytes.size <= 1_500_000 || !DiskImageCache.isPng(bytes)) return bytes
        val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: return bytes
        return try {
            val baos = ByteArrayOutputStream()
            if (bmp.compress(webpLossyFormat(), 88, baos) && baos.size() in 65 until bytes.size) {
                baos.toByteArray()
            } else {
                bytes
            }
        } catch (_: Throwable) {
            bytes
        } finally {
            bmp.recycle()
        }
    }

    /**
     * Decodes a cover, center-crops it to 1:1.48 and scales to 192x192 (matching `fit_cover_square`),
     * persists that compact WebP q85 to disk when fresh/unresized, and returns RGBA bytes.
     */
    private fun decodeAndCacheCover192(
        bytes: ByteArray,
        file: File,
        keyFile: File?,
        fresh: Boolean,
        targetAspect: Float = 1f / 1.48f,
    ): Triple<Int, Int, ByteArray>? {
        val bounds = BitmapFactory.Options().apply { inJustDecodeBounds = true }
        BitmapFactory.decodeByteArray(bytes, 0, bytes.size, bounds)
        val rawW = bounds.outWidth
        val rawH = bounds.outHeight
        if (rawW <= 0 || rawH <= 0) return null
        val targetPx = DiskImageCache.COVER_PX
        var sample = 1
        while (rawW / (sample * 2) >= targetPx && rawH / (sample * 2) >= targetPx) sample *= 2
        val opts = BitmapFactory.Options().apply {
            inSampleSize = sample
            inPreferredConfig = Bitmap.Config.ARGB_8888
        }
        val decoded = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, opts) ?: return null
        val outBmp = if (decoded.width == targetPx && decoded.height == targetPx) {
            if (decoded.config == Bitmap.Config.ARGB_8888) decoded else decoded.copy(Bitmap.Config.ARGB_8888, false).also { decoded.recycle() }
        } else {
            val srcAspect = decoded.width.toFloat() / decoded.height.toFloat()
            val (cropW, cropH) = if (srcAspect > targetAspect) {
                (decoded.height * targetAspect) to decoded.height.toFloat()
            } else {
                decoded.width.toFloat() to (decoded.width / targetAspect)
            }
            val ox = ((decoded.width - cropW) * 0.5f).toInt().coerceIn(0, decoded.width - 1)
            val oy = ((decoded.height - cropH) * 0.5f).toInt().coerceIn(0, decoded.height - 1)
            val cw = cropW.toInt().coerceIn(1, decoded.width - ox)
            val ch = cropH.toInt().coerceIn(1, decoded.height - oy)
            val fitted = Bitmap.createBitmap(targetPx, targetPx, Bitmap.Config.ARGB_8888)
            Canvas(fitted).drawBitmap(
                decoded,
                Rect(ox, oy, ox + cw, oy + ch),
                Rect(0, 0, targetPx, targetPx),
                Paint(Paint.FILTER_BITMAP_FLAG),
            )
            decoded.recycle()
            fitted
        }
        return try {
            if (fresh || rawW != targetPx || rawH != targetPx) {
                val baos = ByteArrayOutputStream()
                if (outBmp.compress(webpLossyFormat(), 85, baos) && baos.size() > 64) {
                    val encoded = baos.toByteArray()
                    DiskImageCache.writeAtomic(file, encoded)
                    if (keyFile != null) DiskImageCache.writeAtomic(keyFile, encoded)
                }
            }
            val buf = ByteBuffer.allocate(targetPx * targetPx * 4)
            outBmp.copyPixelsToBuffer(buf)
            Triple(targetPx, targetPx, buf.array())
        } finally {
            outBmp.recycle()
        }
    }

    // Addresses carry the item's memo (MemoUrl): the extension gets it back when the item is opened again.
    private fun mangaToJson(sourceId: Long, m: SManga): JSONObject = JSONObject().apply {
        put("source_id", sourceId)
        put("url", MemoUrl.encode(m.urlOrEmpty(), m.memo))
        put("title", m.titleOrEmpty())
        put("author", m.author ?: "")
        put("artist", m.artist ?: "")
        put("description", m.description ?: "")
        put("genre", m.genre ?: "")
        put("status", m.status)
        put("thumbnail_url", m.thumbnail_url ?: "")
    }

    private fun animeToJson(sourceId: Long, a: SAnime): JSONObject = JSONObject().apply {
        put("source_id", sourceId)
        put("url", MemoUrl.encode(a.urlOrEmpty(), a.memo))
        put("title", a.titleOrEmpty())
        put("author", a.author ?: "")
        put("artist", a.artist ?: "")
        put("description", a.description ?: "")
        put("genre", a.genre ?: "")
        put("status", a.status)
        put("thumbnail_url", a.thumbnail_url ?: "")
        put("kind", 1)
    }

    private fun episodeToJson(e: SEpisode): JSONObject = JSONObject().apply {
        put("url", MemoUrl.encode(e.url, e.memo))
        put("name", e.name)
        put("scanlator", e.scanlator ?: "")
        put("chapter_number", e.episode_number.toDouble())
        put("date_upload", e.date_upload)
    }

    private fun chapterToJson(c: SChapter): JSONObject = JSONObject().apply {
        put("url", MemoUrl.encode(c.url, c.memo))
        put("name", c.name)
        put("scanlator", c.scanlator ?: "")
        put("chapter_number", c.chapter_number.toDouble())
        put("date_upload", c.date_upload)
    }

    fun clearCloudflareClearance(url: String) {
        val httpUrl = url.toHttpUrlOrNull() ?: return
        runCatching {
            network.cookieJar.remove(httpUrl, listOf("cf_clearance"))
            android.webkit.CookieManager.getInstance().flush()
        }
    }

    private fun friendlyError(t: Throwable): String {
        val msg = t.message ?: t.javaClass.simpleName
        return if (msg.contains("403") || msg.contains("503") || msg.contains("Cloudflare", true)) {
            "$msg — tap WebView to solve Cloudflare"
        } else {
            msg
        }
    }
}

internal const val REPO_INCOMPATIBLE_MARKER = "holo:incompatible-repo"

/** Returns true when `raw` is a desktop/iOS converted module repo (Wasm or JS), which Android marks incompatible. */
internal fun isConvertedRepoJson(raw: String): Boolean {
    val trimmed = raw.trimStart()
    if (!trimmed.startsWith("{")) return false
    return try {
        val obj = JSONObject(trimmed)
        val format = obj.optString("format", "").lowercase()
        format.startsWith("holo-") || obj.optJSONArray("extensions") != null
    } catch (_: Throwable) {
        false
    }
}

internal fun arrayHasConvertedModuleEntries(arr: JSONArray): Boolean {
    for (i in 0 until arr.length()) {
        val o = arr.optJSONObject(i) ?: continue
        if (o.optString("module", "").isNotEmpty() && o.optString("apk", "").isEmpty()) {
            return true
        }
        // LNReader v3.0.0 plugins.min.json entry: { id, name, site, lang, version, url }
        if (o.optString("pkg", "").isEmpty()
            && o.optString("apk", "").isEmpty()
            && o.optString("id", "").isNotEmpty()
            && o.optString("site", "").isNotEmpty()
            && o.optString("url", "").isNotEmpty()
        ) {
            return true
        }
    }
    return false
}

/** Parses a Mihon/Aniyomi `index.min.json` array while skipping torrent, converted Wasm/JS, and LNReader entries. */
internal fun parseRepoJsonArray(arr: JSONArray, baseUrl: String, installedVersions: Map<String, Long>): JSONArray {
    val out = JSONArray()
    for (i in 0 until arr.length()) {
        val o = arr.optJSONObject(i) ?: continue
        if (o.optInt("torrent", 0) == 1) continue
        if (o.optString("module", "").isNotEmpty() && o.optString("apk", "").isEmpty()) continue
        val pkg = o.optString("pkg", "")
        if (pkg.isEmpty() || o.optString("apk", "").isEmpty()) continue
        val sids = JSONArray()
        val srcs = o.optJSONArray("sources")
        if (srcs != null) {
            for (j in 0 until srcs.length()) {
                val idStr = srcs.optJSONObject(j)?.optString("id", "") ?: ""
                idStr.toLongOrNull()?.let { sids.put(it) }
            }
        }
        out.put(JSONObject().apply {
            put("name", o.optString("name", "").removePrefix("Tachiyomi: ").removePrefix("Aniyomi: "))
            put("kind", if (pkg.contains(".animeextension.")) 1 else 0)
            put("pkg", pkg)
            put("apk", o.optString("apk", ""))
            put("lang", o.optString("lang", ""))
            put("code", o.optLong("code", 0))
            put("version", o.optString("version", ""))
            put("nsfw", o.optInt("nsfw", 0))
            put("cloudflare", o.optBoolean("cloudflare", false) || o.optInt("cloudflare", 0) != 0)
            put("repo_base_url", baseUrl)
            put("installed_code", installedVersions[pkg] ?: 0L)
            put("source_ids", sids)
        })
    }
    return out
}
