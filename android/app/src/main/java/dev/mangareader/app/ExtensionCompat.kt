package dev.mangareader.app

import kotlinx.serialization.InternalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.internal.GeneratedSerializer

/**
 * Guards [GeneratedSerializer.typeParametersSerializers] on `minSdk < 24` builds where D8/R8
 * strips default interface methods into `$-CC` while runtime-loaded extension APKs still rely
 * on the Java 8 default implementation.
 */
@OptIn(InternalSerializationApi::class)
internal object ExtensionCompat {
    @JvmStatic
    fun typeParametersSerializers(gs: GeneratedSerializer<*>): Array<KSerializer<*>> =
        try {
            gs.typeParametersSerializers()
        } catch (_: AbstractMethodError) {
            emptyArray()
        }
}
