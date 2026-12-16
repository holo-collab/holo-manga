package dev.mangareader.app

import kotlinx.serialization.InternalSerializationApi
import kotlinx.serialization.KSerializer
import kotlinx.serialization.internal.GeneratedSerializer
import org.junit.Assert.assertEquals
import org.junit.Test
import java.lang.reflect.Proxy

@OptIn(InternalSerializationApi::class)
class ExtensionCompatTest {
    @Test
    fun missingTypeParametersSerializersFallsBackToEmptyArray() {
        val fake = Proxy.newProxyInstance(
            GeneratedSerializer::class.java.classLoader,
            arrayOf(GeneratedSerializer::class.java),
        ) { _, method, _ ->
            when (method.name) {
                "typeParametersSerializers" -> throw AbstractMethodError("missing default interface method")
                "childSerializers" -> emptyArray<KSerializer<*>>()
                else -> throw UnsupportedOperationException(method.name)
            }
        } as GeneratedSerializer<*>

        assertEquals(0, ExtensionCompat.typeParametersSerializers(fake).size)

        val cls = Class.forName("kotlinx.serialization.internal.PluginGeneratedSerialDescriptor")
        val ctor = cls.getConstructor(String::class.java, GeneratedSerializer::class.java, Int::class.javaPrimitiveType)
        val descriptor = ctor.newInstance("test.Dto", fake, 0)
        // hashCode() computes typeParameterDescriptors.hashCode(), which invokes the instrumented call site.
        descriptor.hashCode()
    }
}
