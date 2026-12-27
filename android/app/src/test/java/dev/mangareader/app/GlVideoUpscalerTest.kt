package dev.mangareader.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class GlVideoUpscalerTest {
    @Test
    fun modeNormalizationOnlyEnablesGsrAndFsr() {
        assertEquals("gsr", GlVideoUpscalerRules.normalizeMode("gsr"))
        assertEquals("gsr", GlVideoUpscalerRules.normalizeMode(" GSR "))
        assertEquals("fsr", GlVideoUpscalerRules.normalizeMode("fsr"))
        assertEquals("", GlVideoUpscalerRules.normalizeMode("off"))
        assertEquals("", GlVideoUpscalerRules.normalizeMode("none"))
        assertEquals("", GlVideoUpscalerRules.normalizeMode("anime4k"))
        assertEquals("", GlVideoUpscalerRules.normalizeMode("nis"))
        assertEquals("", GlVideoUpscalerRules.normalizeMode(null))
        assertTrue(GlVideoUpscalerRules.isActiveMode("gsr"))
        assertTrue(GlVideoUpscalerRules.isActiveMode("fsr"))
        assertFalse(GlVideoUpscalerRules.isActiveMode("off"))
        assertFalse(GlVideoUpscalerRules.isActiveMode("anime4k"))
    }

    @Test
    fun shadersUseValidEs300AndOesDirectives() {
        assertTrue(GlVideoUpscalerRules.VERT_300_ES.startsWith("#version 300 es"))
        assertTrue(GlVideoUpscalerRules.FRAG_GSR_300_ES.contains("GL_OES_EGL_image_external_essl3"))
        assertTrue(GlVideoUpscalerRules.FRAG_GSR_300_ES.contains("samplerExternalOES"))
        assertTrue(GlVideoUpscalerRules.FRAG_GSR_300_ES.contains("uStMatrix"))
        assertTrue(GlVideoUpscalerRules.FRAG_FSR_EASU_OES_300_ES.contains("GL_OES_EGL_image_external_essl3"))
        assertTrue(GlVideoUpscalerRules.FRAG_FSR_EASU_OES_300_ES.contains("samplerExternalOES"))
        assertTrue(GlVideoUpscalerRules.FRAG_FSR_RCAS_2D_300_ES.contains("texelFetch"))
        assertTrue(GlVideoUpscalerRules.FRAG_FSR_RCAS_2D_300_ES.contains("uSharpness"))
    }
}
