import java.util.zip.ZipEntry
import java.util.zip.ZipFile
import java.util.zip.ZipOutputStream

plugins {
    alias(libs.plugins.kotlin.jvm)
    application
}

application {
    applicationName = "scancore-host"
    mainClass.set("com.mediumdev.scancore.host.desktop.MainKt")
    applicationDefaultJvmArgs = listOf("-Xss2m", "-XX:+UseSerialGC", "-XX:TieredStopAtLevel=1", "-Dfile.encoding=UTF-8")
}

dependencies {
    implementation(project(":core"))
    implementation(libs.dex2jar.translator)
    implementation(libs.dex2jar.tools)
    implementation(libs.apk.parser)
    implementation(libs.apksig)
    runtimeOnly(libs.slf4j.nop)
}

val runtimeModules =
    listOf(
        "java.base", "java.desktop", "java.logging", "java.management", "java.prefs", "java.scripting",
        "java.sql", "java.xml", "jdk.dynalink", "jdk.unsupported",
        "jdk.crypto.ec", "jdk.charsets", "jdk.localedata", "jdk.zipfs",
    )

fun platformName(): String {
    val os = System.getProperty("os.name").lowercase()
    val arch = System.getProperty("os.arch").lowercase().let { if (it == "amd64" || it == "x86_64") "x64" else if (it == "aarch64") "arm64" else it }
    return when {
        os.startsWith("windows") -> "windows-$arch"
        os.startsWith("mac") -> "macos-$arch"
        else -> "linux-$arch"
    }
}

fun sqliteNative(): String {
    val os = System.getProperty("os.name").lowercase()
    val arch = System.getProperty("os.arch").lowercase().let { if (it == "amd64") "x86_64" else it }
    return "org/sqlite/native/" + when {
        os.startsWith("windows") -> "Windows/${if (arch == "x86_64") "x86_64" else arch}/"
        os.startsWith("mac") -> "Mac/${if (arch == "aarch64") "aarch64" else "x86_64"}/"
        else -> "Linux/${if (arch == "aarch64") "aarch64" else "x86_64"}/"
    }
}

val hostVersion = "19"

val runtimeImage by tasks.registering {
    dependsOn("installDist")
    val out = layout.buildDirectory.dir("runtime/scancore-extensions-runtime")
    inputs.dir(layout.buildDirectory.dir("install/scancore-host/lib"))
    inputs.property("modules", runtimeModules)
    inputs.property("hostVersion", hostVersion)
    outputs.dir(out)
    doLast {
        val dir = out.get().asFile
        dir.deleteRecursively()
        val javaHome = File(System.getProperty("java.home"))
        val suffix = if (System.getProperty("os.name").startsWith("Windows")) ".exe" else ""
        val run = { program: File, args: List<String> ->
            val process = ProcessBuilder(listOf(program.path) + args).redirectErrorStream(true).start()
            val log = process.inputStream.bufferedReader().readText()
            check(process.waitFor() == 0) { "${program.name} failed:\n$log" }
        }
        val major = JavaVersion.current().majorVersion.toInt()
        run(
            File(javaHome, "bin/jlink$suffix"),
            listOf(
                "--add-modules", runtimeModules.joinToString(","), "--strip-debug", "--no-header-files",
                "--no-man-pages", "--compress", if (major >= 21) "zip-6" else "2", "--output", dir.path,
            ),
        )
        run(File(dir, "bin/java$suffix"), listOf("-XX:+UseG1GC", "-Xshare:dump"))
        val lib = File(dir, "lib/host").apply { mkdirs() }
        val keep = sqliteNative()
        for (jar in layout.buildDirectory.dir("install/scancore-host/lib").get().asFile.listFiles()!!) {
            val target = File(lib, jar.name)
            if (!jar.name.startsWith("sqlite-jdbc")) {
                jar.copyTo(target)
                continue
            }
            ZipFile(jar).use { zip ->
                ZipOutputStream(target.outputStream().buffered()).use { zipOut ->
                    for (entry in zip.entries()) {
                        if (entry.name.startsWith("org/sqlite/native/") && !entry.isDirectory && !entry.name.startsWith(keep)) continue
                        zipOut.putNextEntry(ZipEntry(entry.name))
                        zip.getInputStream(entry).use { it.copyTo(zipOut) }
                        zipOut.closeEntry()
                    }
                }
            }
        }
        File(dir, "scancore-runtime.json").writeText("""{"host": "$hostVersion", "java": "$major", "platform": "${platformName()}"}""" + "\n")
    }
}
