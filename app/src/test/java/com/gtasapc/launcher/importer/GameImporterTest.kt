package com.gtasapc.launcher.importer

import com.gtasapc.launcher.storage.DirectGameFs
import com.gtasapc.launcher.storage.ImportLocation
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class GameImporterTest {
    @get:Rule val tmp = TemporaryFolder()

    private fun source(): File = tmp.newFolder("src").also {
        File(it, "data").mkdirs()
        File(it, "data/a.dat").writeText("hello")
        File(it, "b.bin").writeBytes(ByteArray(3_000_000) { i -> i.toByte() })
    }

    @Test fun copiesAndWritesMarker() = runBlocking {
        val src = source()
        val dest = File(tmp.root, "dest")
        val r = GameImporter(DirectGameFs(src), dest, { Long.MAX_VALUE / 2 }).run { }
        assertTrue(r.toString(), r is GameImporter.Result.Success)
        assertEquals("hello", File(dest, "data/a.dat").readText())
        assertEquals(3_000_000L, File(dest, "b.bin").length())
        assertTrue(ImportLocation.isComplete(dest))
        assertFalse(dest.walkTopDown().any { it.name.endsWith(".part") })
    }

    @Test fun secondRunSkipsExistingFiles() = runBlocking {
        val src = source()
        val dest = File(tmp.root, "dest")
        val imp = GameImporter(DirectGameFs(src), dest, { Long.MAX_VALUE / 2 })
        imp.run { }
        val r = imp.run { } as GameImporter.Result.Success
        assertEquals(2, r.skipped)
    }

    @Test fun insufficientSpaceFailsBeforeCopying() = runBlocking {
        val dest = File(tmp.root, "dest")
        val r = GameImporter(DirectGameFs(source()), dest, { 0L }).run { }
        assertTrue(r is GameImporter.Result.Failure)
        assertFalse(File(dest, "b.bin").exists())
        assertFalse(ImportLocation.isComplete(dest))
    }

    @Test fun emptySourceFails() = runBlocking {
        val r = GameImporter(DirectGameFs(tmp.newFolder("e")), File(tmp.root, "d"), { Long.MAX_VALUE / 2 }).run { }
        assertTrue(r is GameImporter.Result.Failure)
    }
}
