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
    api(libs.okhttp.zstd)
    api(libs.okhttp.dnsoverhttps)
    api(libs.okio)
    api(libs.jsoup)
    api(libs.rxjava)
    api(libs.injekt)
    api(libs.nanohttpd)
    api(libs.androidx.preference)
    api(libs.quickjs.android)
}
