// The extension host inside the Android app: the same API and protocol as
// desktop (api/, core/ sources), on Android itself, so extensions load as
// they do in Mihon, without conversion. Built into a library module the app's APK includes.
plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "com.mediumdev.scancore.host.android"
    compileSdk { version = release(37) { minorApiLevel = 0 } }
    defaultConfig {
        minSdk = 28
        consumerProguardFiles("consumer-rules.pro")
    }
    sourceSets["main"].kotlin.directories += listOf("../api/src/main/kotlin", "../core/src/main/kotlin", "../compat/src/main/java/app/cash")
    sourceSets["main"].resources.directories += "../core/src/main/resources"
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    api(libs.coroutines.core)
    api(libs.coroutines.android)
    api(libs.serialization.json)
    api(libs.serialization.json.okio)
    api(libs.serialization.protobuf)
    api(libs.okhttp.core)
    api(libs.okhttp.brotli)
    // Keiyoushi's extensions decompress Zstd themselves (Mihon ships it too).
    api(libs.okhttp.zstd)
    api(libs.okhttp.dnsoverhttps)
    api(libs.okio)
    api(libs.jsoup)
    api(libs.rxjava)
    api(libs.injekt)
    // Aniyomi's local video servers (HttpServer).
    api(libs.nanohttpd)
    api(libs.androidx.preference)
    api(libs.quickjs.android)
}
