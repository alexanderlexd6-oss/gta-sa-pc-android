package com.gtasapc.launcher

import android.app.Application
import com.gtasapc.launcher.diagnostics.AppLog

class LauncherApp : Application() {
    override fun onCreate() {
        super.onCreate()
        AppLog.init(this)
        installCrashHandler()
        AppLog.i("App", "Launcher ${BuildConfig.VERSION_NAME} iniciado (pid=${android.os.Process.myPid()})")
    }

    private fun installCrashHandler() {
        val previous = Thread.getDefaultUncaughtExceptionHandler()
        Thread.setDefaultUncaughtExceptionHandler { thread, throwable ->
            AppLog.e("CRASH", "Excepción no controlada en hilo '${thread.name}'", throwable)
            AppLog.flushBlocking()
            previous?.uncaughtException(thread, throwable)
        }
    }
}
