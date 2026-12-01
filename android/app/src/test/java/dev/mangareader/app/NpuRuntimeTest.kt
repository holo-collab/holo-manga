package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.nio.file.Files

class NpuRuntimeTest {
    @Test
    fun theQualcommDelegateIsDownloadedNotShipped() {
        val files = NpuRuntime.downloads("V79")
        assertEquals(
            setOf("jni/arm64-v8a/libQnnTFLiteDelegate.so"),
            files["https://repo1.maven.org/maven2/com/qualcomm/qti/qnn-litert-delegate/2.51.0/qnn-litert-delegate-2.51.0.aar"],
        )
        assertTrue(files.getValue("https://repo1.maven.org/maven2/com/qualcomm/qti/qnn-runtime/2.51.0/qnn-runtime-2.51.0.aar")
            .contains("jni/arm64-v8a/libQnnHtpV79Skel.so"))
    }

    @Test
    fun anInstallWithoutTheDelegateIsIncomplete() {
        val dir = Files.createTempDirectory("npu").toFile()
        for (n in listOf("libQnnHtp.so", "libQnnSystem.so", "libQnnHtpPrepare.so", "libQnnHtpV79Stub.so", "libQnnHtpV79Skel.so")) File(dir, n).writeText("x")
        assertFalse(NpuRuntime.isComplete(dir, "V79"))
        File(dir, "libQnnTFLiteDelegate.so").writeText("x")
        assertTrue(NpuRuntime.isComplete(dir, "V79"))
    }

    @Test
    fun anInstallWithoutThePrepareLibraryIsIncomplete() {
        // The translation models are prepared for the chip on the phone; without
        // this library every model falls back to the processor.
        val dir = Files.createTempDirectory("npu").toFile()
        for (n in listOf("libQnnHtp.so", "libQnnSystem.so", "libQnnHtpV79Stub.so", "libQnnHtpV79Skel.so", "libQnnTFLiteDelegate.so")) File(dir, n).writeText("x")
        assertFalse(NpuRuntime.isComplete(dir, "V79"))
    }
}
