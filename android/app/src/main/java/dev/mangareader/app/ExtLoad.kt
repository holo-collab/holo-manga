package dev.mangareader.app

/**
 * What counts as installed after the extensions were loaded: a file that is there but gave no
 * sources (its classes would not load) is not installed, and says why.
 */
object ExtLoad {
    /** The versions of the packages that really gave at least one source. */
    fun loadedVersions(files: Map<String, Long>, sourcesPerPackage: Map<String, Int>): Map<String, Long> =
        files.filterKeys { (sourcesPerPackage[it] ?: 0) > 0 }

    /** Why an extension that was saved is not in use: the load error, or that it gave no sources. */
    fun notLoadedWhy(error: String?): String =
        if (error.isNullOrBlank()) "the extension did not load: it gave no sites" else "the extension did not load: $error"
}
