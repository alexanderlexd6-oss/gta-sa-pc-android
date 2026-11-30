package com.gtasapc.launcher.compat

import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class DeviceCompatTest {
    /** Motorola One Fusion: Snapdragon 710, 4 GB, Android 11, ARM64. */
    private val motoOneFusion = DeviceInfo(
        manufacturer = "motorola", model = "motorola one fusion", hardware = "qcom", sdkInt = 30, androidRelease = "11",
        supportedAbis = listOf("arm64-v8a", "armeabi-v7a", "armeabi"), supports64Bit = true, supportsArm64 = true,
        processIs64Bit = true, totalRamBytes = 3_700L * 1024 * 1024, availRamBytes = 1_500L * 1024 * 1024,
        glEsVersionRaw = 0x00030002, vulkanVersionRaw = (1 shl 22) or (1 shl 12),
    )

    @Test fun targetDeviceHasNoBlockers() {
        val issues = DeviceCompat.evaluate(motoOneFusion)
        assertTrue(DeviceCompat.blockers(issues).isEmpty())
        assertTrue(issues.any { it.code == "ANDROID_11_STORAGE" })
        assertTrue(issues.any { it.code == "RAM_4GB" })
    }

    @Test fun x86DeviceIsBlocked() {
        val d = motoOneFusion.copy(supportedAbis = listOf("x86_64", "x86"), supportsArm64 = false)
        assertEquals(listOf("NO_ARM64"), DeviceCompat.blockers(DeviceCompat.evaluate(d)).map { it.code })
    }

    @Test fun versionTextFormatting() {
        assertEquals("3.2", motoOneFusion.glEsVersionText)
        assertEquals("1.1", motoOneFusion.vulkanVersionText)
    }
}
