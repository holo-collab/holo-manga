package dev.mangareader.app

import java.io.File
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * Rust looks up the Kotlin methods it calls by exact JNI signature, and a miss is
 * silent on the phone. This reads every `jni_str!("name"), jni_sig!("sig")` pair in
 * the app crate and checks MainActivity really has a method with that signature.
 */
class RustCallsTest {
    private fun descriptor(c: Class<*>): String = when {
        c == Void.TYPE -> "V"
        c == java.lang.Boolean.TYPE -> "Z"
        c == java.lang.Integer.TYPE -> "I"
        c == java.lang.Long.TYPE -> "J"
        c == java.lang.Float.TYPE -> "F"
        c == java.lang.Double.TYPE -> "D"
        c == java.lang.Byte.TYPE -> "B"
        c == java.lang.Short.TYPE -> "S"
        c == java.lang.Character.TYPE -> "C"
        c.isArray -> "[" + descriptor(c.componentType!!)
        else -> "L" + c.name.replace('.', '/') + ";"
    }

    @Test
    fun every_method_rust_calls_exists_with_that_signature() {
        val src = File("../../crates/app/src/lib.rs").readText()
        val calls = Regex("""jni_str!\("(\w+)"\)\s*,\s*jni_sig!\("([^"]+)"\)""").findAll(src)
            .map { it.groupValues[1] to it.groupValues[2] }
            .filter { it.second.startsWith("(") }.toSet()
        assertTrue("found the calls", calls.size > 20)
        val have = MainActivity::class.java.declaredMethods.map { m ->
            m.name to "(" + m.parameterTypes.joinToString("") { descriptor(it) } + ")" + descriptor(m.returnType)
        }.toSet()
        val missing = calls.filter { it !in have }
        assertTrue("MainActivity lacks: $missing", missing.isEmpty())
    }
}
