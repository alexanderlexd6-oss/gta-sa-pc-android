package com.gtasapc.launcher.controls

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

class ControlBindingsTest {
    @Test fun sheetHasTwentyActionsWithUniqueIds() {
        assertEquals(20, ControlAction.entries.size)
        assertEquals(20, ControlAction.entries.map { it.id }.toSet().size)
    }

    @Test fun defaultsMatchControlSheetBadges() {
        val d = ControlBindings.default()
        assertEquals(PadButton.CIRCLE, d.buttonFor(ControlAction.DISPARAR))
        assertEquals(PadButton.SQUARE, d.buttonFor(ControlAction.SALTAR))
        assertEquals(PadButton.CROSS, d.buttonFor(ControlAction.CORRER))
        assertEquals(PadButton.TRIANGLE, d.buttonFor(ControlAction.ENTRAR))
        assertEquals(PadButton.CROSS, d.buttonFor(ControlAction.ACELERAR))
        assertEquals(PadButton.SQUARE, d.buttonFor(ControlAction.FRENAR))
        assertEquals(PadButton.TRIANGLE, d.buttonFor(ControlAction.SALIR))
        assertEquals(7, d.padButtons.size)
        assertTrue(d.validate().isEmpty())
    }

    @Test fun sameButtonMeansDifferentThingsPerContext() {
        val d = ControlBindings.default()
        assertEquals(ControlAction.CORRER, d.resolve(PadButton.CROSS, InputContext.ON_FOOT))
        assertEquals(ControlAction.ACELERAR, d.resolve(PadButton.CROSS, InputContext.VEHICLE))
        assertEquals(ControlAction.ENTRAR, d.resolve(PadButton.TRIANGLE, InputContext.ON_FOOT))
        assertEquals(ControlAction.SALIR, d.resolve(PadButton.TRIANGLE, InputContext.VEHICLE))
        assertNull(d.resolve(PadButton.CIRCLE, InputContext.VEHICLE))
    }

    @Test fun conflictsAreDetected() {
        val bad = ControlBindings.default().withBinding(ControlAction.GOLPE, PadButton.CIRCLE)
        assertEquals(1, bad.validate().size)
        // una acción ANY choca con cualquier contexto
        val bad2 = ControlBindings.default().withBinding(ControlAction.PAUSA, PadButton.CROSS)
        assertEquals(2, bad2.validate().size)
    }

    @Test fun jsonRoundTripAndUnknownKeysIgnored() {
        val b = ControlBindings.default().withBinding(ControlAction.MAPA, PadButton.SQUARE).withBinding(ControlAction.SALTAR, null)
        assertEquals(b, ControlBindings.fromJson(b.toJson()))
        val j = b.toJson()
        j.getJSONObject("pad").put("accion_inexistente", "CROSS").put("jump", "BOTON_RARO")
        assertEquals(b, ControlBindings.fromJson(j))
    }

    @Test fun keyCodeResolution() {
        val d = ControlBindings.default()
        assertEquals(ControlAction.DISPARAR, d.resolveKeyCode(PadButton.CIRCLE.androidKeyCode, InputContext.ON_FOOT))
        assertNull(d.resolveKeyCode(-1, InputContext.ON_FOOT))
    }
}
