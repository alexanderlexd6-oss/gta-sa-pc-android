package com.gtasapc.launcher.storage

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class UriPathResolverTest {
    @Test fun primaryVolume() {
        assertEquals("/storage/emulated/0/GTASA", UriPathResolver.documentIdToPath("primary:GTASA"))
        assertEquals("/storage/emulated/0/Games/GTA SA", UriPathResolver.documentIdToPath("primary:Games/GTA SA/"))
        assertEquals("/storage/emulated/0", UriPathResolver.documentIdToPath("primary:"))
    }

    @Test fun sdCardVolume() {
        assertEquals("/storage/1A2B-3C4D/GTASA", UriPathResolver.documentIdToPath("1A2B-3C4D:GTASA"))
    }

    @Test fun unsupportedIds() {
        assertNull(UriPathResolver.documentIdToPath("sin-dos-puntos"))
        assertNull(UriPathResolver.documentIdToPath("raw:/storage/x"))
        assertNull(UriPathResolver.documentIdToPath(":x"))
    }

    @Test fun gamePathsJoinAndSplit() {
        assertEquals("a/b/c", GamePaths.join("a", "/b\\", "c"))
        assertEquals("", GamePaths.join("", ""))
    }
}
