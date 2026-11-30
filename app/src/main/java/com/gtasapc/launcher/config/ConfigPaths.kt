package com.gtasapc.launcher.config

import android.content.Context
import java.io.File

object ConfigPaths {
    fun dir(context: Context) = File(context.filesDir, "config")
    fun configFile(context: Context) = File(dir(context), "game_config.json")
    fun controlsFile(context: Context) = File(dir(context), "controls.json")
}
