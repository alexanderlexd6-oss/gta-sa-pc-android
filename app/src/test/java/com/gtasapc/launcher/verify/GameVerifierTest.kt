package com.gtasapc.launcher.verify

import com.gtasapc.launcher.storage.DirectGameFs
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.RandomAccessFile

class GameVerifierTest {
    @get:Rule val tmp = TemporaryFolder()

    /** Crea archivos sintéticos (dispersos) que cumplen el manifiesto. NO son archivos del juego. */
    private fun buildFakeInstall(root: File, upper: Boolean = false) {
        fun name(p: String) = if (upper) p.uppercase() else p
        for (r in GameManifest.requirements) {
            val f = File(root, name(r.path))
            when (r.kind) {
                Kind.DIRECTORY -> {
                    f.mkdirs()
                    File(f, "x.bin").writeText("x")
                }
                Kind.FILE -> {
                    f.parentFile!!.mkdirs()
                    RandomAccessFile(f, "rw").use { raf ->
                        raf.setLength(maxOf(r.minSize, 16))
                        r.magic?.let { raf.seek(0); raf.write(it.toByteArray(Charsets.US_ASCII)) }
                    }
                }
            }
        }
    }

    @Test fun completeInstallPasses() {
        val root = tmp.newFolder("ok")
        buildFakeInstall(root)
        val report = GameVerifier().verify(DirectGameFs(root))
        assertTrue(report.toText(), report.isComplete)
        assertTrue(report.failures.isEmpty())
        assertNotNull(report.exeSha256)
    }

    @Test fun isCaseInsensitive() {
        val root = tmp.newFolder("upper")
        buildFakeInstall(root, upper = true)
        assertTrue(GameVerifier().verify(DirectGameFs(root)).isComplete)
    }

    @Test fun missingCriticalFileFails() {
        val root = tmp.newFolder("missing")
        buildFakeInstall(root)
        assertTrue(File(root, "data/gta.dat").delete())
        val report = GameVerifier().verify(DirectGameFs(root))
        assertFalse(report.isComplete)
        assertEquals(listOf("data/gta.dat"), report.criticalFailures.map { it.requirement.path })
        assertEquals(CheckStatus.MISSING, report.criticalFailures.single().status)
    }

    @Test fun truncatedAndCorruptImgDetected() {
        val root = tmp.newFolder("bad")
        buildFakeInstall(root)
        File(root, "models/gta3.img").also { RandomAccessFile(it, "rw").use { r -> r.setLength(1024) } }
        RandomAccessFile(File(root, "anim/anim.img"), "rw").use { it.seek(0); it.write("XXXX".toByteArray()) }
        val byPath = GameVerifier().verify(DirectGameFs(root)).criticalFailures.associateBy { it.requirement.path }
        assertEquals(CheckStatus.TOO_SMALL, byPath["models/gta3.img"]?.status)
        assertEquals(CheckStatus.BAD_HEADER, byPath["anim/anim.img"]?.status)
    }

    @Test fun missingRecommendedDirOnlyWarns() {
        val root = tmp.newFolder("warn")
        buildFakeInstall(root)
        File(root, "movies").deleteRecursively()
        val report = GameVerifier().verify(DirectGameFs(root))
        assertTrue(report.isComplete)
        assertEquals(listOf("movies"), report.recommendedFailures.map { it.requirement.path })
    }

    @Test fun emptyFolderIsIncomplete() {
        val report = GameVerifier().verify(DirectGameFs(tmp.newFolder("empty")))
        assertFalse(report.isComplete)
        assertNull(report.exeSizeBytes)
    }

    @Test fun rootFinderFindsNestedGame() {
        val root = tmp.newFolder("parent")
        buildFakeInstall(File(root, "Games/GTA San Andreas").also { it.mkdirs() })
        assertEquals("Games/GTA San Andreas", GameRootFinder.find(DirectGameFs(root)))
        assertNull(GameRootFinder.find(DirectGameFs(tmp.newFolder("nothing"))))
    }
}
