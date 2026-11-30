package com.gtasapc.launcher.config

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File

class GameConfigTest {
    @get:Rule val tmp = TemporaryFolder()

    @Test fun sanitizeClampsEverything() {
        val c = GameConfig(
            resolutionScalePercent = 500, targetFps = 144, drawDistancePercent = -3, msaaSamples = 7,
            memoryBudgetMb = 1, masterVolumePercent = 900, touchControlsOpacityPercent = -1,
        ).sanitized()
        assertEquals(100, c.resolutionScalePercent)
        assertEquals(60, c.targetFps)
        assertEquals(20, c.drawDistancePercent)
        assertEquals(4, c.msaaSamples)
        assertEquals(256, c.memoryBudgetMb)
        assertEquals(100, c.masterVolumePercent)
        assertEquals(0, c.touchControlsOpacityPercent)
    }

    @Test fun jsonRoundTrip() {
        val c = GameConfig(graphicsApi = GraphicsApi.VULKAN, language = GameLanguage.SPANISH, showFpsCounter = true, resolutionScalePercent = 55)
        assertEquals(c, GameConfig.fromJson(c.toJson()))
    }

    @Test fun fromJsonToleratesGarbageAndMissingKeys() {
        val c = GameConfig.fromJson(JSONObject("""{"graphicsApi":"NOPE","targetFps":30}"""))
        assertEquals(GraphicsApi.AUTO, c.graphicsApi)
        assertEquals(GameConfig().resolutionScalePercent, c.resolutionScalePercent)
    }

    @Test fun defaultsForFourGbAreConservative() {
        val c = GameConfig.defaultsFor(3_700L * 1024 * 1024)
        assertEquals(30, c.targetFps)
        assertTrue(c.resolutionScalePercent < 100)
        assertTrue(c.memoryBudgetMb in 512..1536)
    }

    @Test fun storeSavesAndRecoversFromCorruptFile() {
        val file = File(tmp.root, "cfg/game_config.json")
        val store = ConfigStore(file)
        assertNull(store.load())
        store.save(GameConfig(resolutionScalePercent = 60))
        assertEquals(60, store.load()?.resolutionScalePercent)
        file.writeText("{esto no es json")
        assertNull(store.load())
        assertTrue(file.parentFile!!.listFiles()!!.any { it.name.contains(".corrupt-") })
        assertNotNull(store.loadOrDefault(4L * 1024 * 1024 * 1024))
    }
}
