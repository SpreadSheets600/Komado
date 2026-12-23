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
        versionCode = 1
        versionName = "0.1.0"
        // The one the Rust library was built for: others would install and not start.
        ndk { abiFilters += providers.gradleProperty("abi").getOrElse("arm64-v8a") }
    }
    sourceSets["main"].java.directories += "../vendor/gpui-mobile/src/android/java"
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
