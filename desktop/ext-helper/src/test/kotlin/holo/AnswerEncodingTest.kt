package holo

import java.io.ByteArrayOutputStream
import kotlin.test.Test
import kotlin.test.assertContentEquals

class AnswerEncodingTest {
    @Test
    fun answers_go_out_as_utf8_whatever_the_computer_uses() {
        // Windows' default would turn this into "???".
        val text = "帰還者の魔法 귀환자"
        val bytes = ByteArrayOutputStream()
        utf8Lines(bytes).apply { println(text); flush() }
        assertContentEquals((text + System.lineSeparator()).toByteArray(Charsets.UTF_8), bytes.toByteArray())
    }
}
