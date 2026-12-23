package eu.kanade.tachiyomi

@Suppress("UNUSED")
object AppInfo {
    @Volatile
    private var code: Int = 1

    @Volatile
    private var name: String = "SCANCORE"

    fun set(
        versionCode: Int,
        versionName: String,
    ) {
        code = versionCode
        name = versionName
    }

    fun getVersionCode(): Int = code

    fun getVersionName(): String = name
}
