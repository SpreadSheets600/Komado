// The APK: the Rust library (built by cargo-ndk into src/main/jniLibs), GPUI's activity, the
// extension host and the video player. A module of the Gradle build in ../host.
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
        // Android only installs a build over an older one when this has gone up.
        versionCode = providers.environmentVariable("GITHUB_RUN_NUMBER").getOrElse("1").toInt()
        versionName = "0.3.0"
        // The one the Rust library was built for: others would install and not start.
        ndk { abiFilters += providers.gradleProperty("abi").getOrElse("arm64-v8a") }
    }
    // Forks have no key of ours, and get Gradle's throwaway one.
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
    sourceSets["main"].java.directories += "../vendor/gpui-mobile/src/android/java"
    // The player is drawn by Android, with the fonts and the cat of the rest of the app.
    sourceSets["main"].assets.directories += listOf("../assets/fonts", "../assets/mascot")
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    // Several jars carry these.
    packaging { resources.excludes += setOf("META-INF/{AL2.0,LGPL2.1}", "META-INF/versions/9/OSGI-INF/MANIFEST.MF") }
    lint { abortOnError = false }
}

dependencies {
    implementation(project(":android"))
    implementation(libs.androidx.splashscreen)
    implementation(libs.media3.exoplayer)
    implementation(libs.media3.hls)
    implementation(libs.media3.dash)
    implementation(libs.media3.ui)
}
