plugins {
    alias(libs.plugins.android.application)
}

android {
    namespace = "io.github.spreadsheets600.komado"
    compileSdk { version = release(37) { minorApiLevel = 0 } }
    defaultConfig {
        applicationId = "io.github.spreadsheets600.komado"
        minSdk = 28
        targetSdk = 36
        versionCode = providers.environmentVariable("GITHUB_RUN_NUMBER").getOrElse("1").toInt()
        versionName = file("../Cargo.toml").readLines().first { it.startsWith("version") }.split('"')[1]
        ndk { abiFilters += providers.gradleProperty("abi").getOrElse("arm64-v8a") }
    }
    val keystore = providers.environmentVariable("KOMADO_KEYSTORE").orNull
    if (keystore != null) {
        signingConfigs.getByName("debug") {
            storeFile = file(keystore)
            storeType = "PKCS12"
            storePassword = providers.environmentVariable("KOMADO_KEYSTORE_PASSWORD").get()
            keyAlias = "komado"
            keyPassword = storePassword
        }
    }
    buildFeatures { aidl = true }
    buildTypes { release { signingConfig = signingConfigs.getByName("debug") } }
    sourceSets["main"].java.directories += "../vendor/gpui-mobile/src/android/java"
    sourceSets["main"].assets.directories += listOf("../assets/fonts", "../assets/mascot")
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    packaging { resources.excludes += setOf("META-INF/{AL2.0,LGPL2.1}", "META-INF/versions/9/OSGI-INF/MANIFEST.MF") }
    lint { checkReleaseBuilds = false }
}

dependencies {
    implementation(project(":android"))
    implementation(libs.androidx.core)
    implementation(libs.androidx.splashscreen)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.hls)
    implementation(libs.media3.dash)
    implementation(libs.media3.ui)
}
