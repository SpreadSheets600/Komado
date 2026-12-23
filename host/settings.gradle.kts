rootProject.name = "scancore-host"

pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        gradlePluginPortal()
        mavenCentral()
    }
}

dependencyResolutionManagement {
    repositories {
        mavenCentral()
        google()
        maven("https://packages.jetbrains.team/maven/p/ij/intellij-dependencies") {
            content { includeGroup("org.jetbrains.intellij.deps.jcef") }
        }
    }
}

include(":api", ":compat", ":core", ":desktop", ":testext")

val androidSdk =
    listOfNotNull(System.getenv("ANDROID_SDK_ROOT"), System.getenv("ANDROID_HOME"), System.getProperty("user.home") + "/Android/Sdk")
        .map(::File)
        .firstOrNull { File(it, "platforms").isDirectory }
if (androidSdk != null) {
    include(":android", ":app")
    project(":app").projectDir = file("../android")
    if (!File(rootDir, "local.properties").exists()) File(rootDir, "local.properties").writeText("sdk.dir=${androidSdk.path.replace("\\", "/")}\n")
}
