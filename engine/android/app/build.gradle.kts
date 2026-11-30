// Solo empaqueta libgtasa_engine.so (compilada con cargo-ndk en src/main/jniLibs/arm64-v8a). Sin código Java/Kotlin.
plugins {
    id("com.android.application")
}

android {
    namespace = "com.gtasapc.engine"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.gtasapc.engine"
        minSdk = 30
        targetSdk = 34
        versionCode = 1
        versionName = "0.1.0"
        ndk { abiFilters += "arm64-v8a" }
    }

    buildTypes {
        release { isMinifyEnabled = false }
    }
}
