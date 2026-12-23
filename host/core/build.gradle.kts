plugins {
    alias(libs.plugins.kotlin.jvm)
    `java-library`
}

dependencies {
    api(project(":api"))
    implementation(libs.quickjs.jvm)
    testImplementation(libs.junit)
}
