package com.mediumdev.scancore.host

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import java.io.File

// Extensions of other apps that are one JavaScript file each. The app saves the
// script below a line with its entry in its repository's index ("//{…}").
object Scripts {
    fun load(file: File): LoadedExtension {
        val (first, code) = file.readText().split('\n', limit = 2)
        val entry = Json.parseToJsonElement(first.removePrefix("//")) as JsonObject
        return Mangayomi.load(entry, code)
    }
}

// A source written in JavaScript: its filters and settings are described in
// the app's own form (Codec, SettingsBridge) and not with Mihon's classes.
interface ScriptSource {
    suspend fun filters(): JsonArray

    // A MangasPage or an AnimesPage.
    suspend fun search(
        page: Int,
        query: String,
        filters: JsonArray,
    ): Any

    suspend fun preferences(): JsonArray

    fun setPreference(
        key: String,
        value: JsonElement,
    )
}
