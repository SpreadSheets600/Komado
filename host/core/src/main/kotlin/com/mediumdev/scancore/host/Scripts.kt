package com.mediumdev.scancore.host

import eu.kanade.tachiyomi.source.model.SChapter
import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonArray
import kotlinx.serialization.json.JsonElement
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.addJsonObject
import kotlinx.serialization.json.buildJsonObject
import kotlinx.serialization.json.put
import kotlinx.serialization.json.putJsonArray
import org.jsoup.Jsoup
import org.jsoup.nodes.Element
import org.jsoup.nodes.Node
import org.jsoup.nodes.TextNode
import java.io.File

internal const val SCRIPT_MEMORY = 256L * 1024 * 1024

object Scripts {
    fun load(file: File): LoadedExtension {
        val (first, code) = file.readText().split('\n', limit = 2)
        val entry = Json.parseToJsonElement(first.removePrefix("//")) as JsonObject
        return if ("site" in entry) Novels.load(entry, code) else Mangayomi.load(entry, code)
    }
}

interface ScriptSource {
    suspend fun filters(): JsonArray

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

interface TextSource {
    suspend fun text(chapter: SChapter): JsonArray
}

object ChapterText {
    fun blocks(
        html: String,
        address: String,
    ): JsonArray {
        val page = Page()
        page.children(Jsoup.parseBodyFragment(html, address).body(), Style())
        page.flush("text")
        return JsonArray(page.blocks)
    }

    private data class Style(
        val bold: Boolean = false,
        val italic: Boolean = false,
        val kind: String = "text",
    )

    private val skipped = setOf("script", "style", "noscript", "template", "iframe", "button", "select", "form", "svg")
    private val divider = Regex("""[\s*\-_–—=~•·.#◇◆☆★○●]{3,}|[*◇◆☆★○●]+""")

    private class Page {
        val blocks = ArrayList<JsonElement>()
        private var runs = ArrayList<Pair<StringBuilder, Style>>()

        fun children(
            element: Element,
            style: Style,
        ) = element.childNodes().forEach { visit(it, style) }

        private fun visit(
            node: Node,
            style: Style,
        ) {
            if (node is TextNode) return add(node.wholeText.replace(Regex("""[\s\u00a0]+"""), " "), style)
            if (node !is Element || node.normalName() in skipped) return
            if (node.hasAttr("hidden") || node.attr("style").replace(" ", "").contains("display:none", ignoreCase = true)) return
            when (val name = node.normalName()) {
                "br" -> add("\n", style)
                "hr" -> {
                    flush(style.kind)
                    block("break")
                }
                "img" -> {
                    val url = listOf("data-src", "data-lazy-src", "src").firstNotNullOfOrNull { node.absUrl(it).ifEmpty { null } }
                    if (url != null && url.startsWith("http")) {
                        flush(style.kind)
                        block("image", url)
                    }
                }
                "b", "strong" -> children(node, style.copy(bold = true))
                "i", "em", "cite" -> children(node, style.copy(italic = true))
                else -> {
                    val inside =
                        when (name) {
                            "h1", "h2", "h3", "h4", "h5", "h6" -> style.copy(kind = "heading")
                            "blockquote" -> style.copy(kind = "quote")
                            else -> style
                        }
                    val apart = node.isBlock
                    if (apart) flush(style.kind)
                    if (name == "li") add("• ", inside)
                    children(node, inside)
                    if (name == "td" || name == "th") add("  ", inside)
                    if (apart && name != "td" && name != "th") flush(inside.kind)
                }
            }
        }

        private fun add(
            text: String,
            style: Style,
        ) {
            val last = runs.lastOrNull()
            val ends = last?.first?.lastOrNull()
            val fits = if (ends == null || ends == ' ' || ends == '\n') text.trimStart(' ') else text
            if (fits.isEmpty()) return
            if (last?.second == style) last.first.append(fits) else runs.add(StringBuilder(fits) to style)
        }

        fun flush(kind: String) {
            val whole = runs
            runs = ArrayList()
            var part = ArrayList<Pair<String, Style>>()
            for ((text, style) in whole) {
                text.split(Regex("""\n\s*\n""")).forEachIndexed { at, piece ->
                    if (at > 0) {
                        paragraph(kind, part)
                        part = ArrayList()
                    }
                    val before = part.lastOrNull()?.first
                    if (piece.startsWith("\n") && before != null && before.endsWith("\n")) {
                        paragraph(kind, part)
                        part = ArrayList()
                    }
                    if (piece.isNotEmpty()) part.add(piece to style)
                }
            }
            paragraph(kind, part)
        }

        private fun paragraph(
            kind: String,
            runs: List<Pair<String, Style>>,
        ) {
            val text = runs.joinToString("") { it.first }.trim()
            if (text.isEmpty()) return
            if (divider.matches(text)) return block("break")
            blocks +=
                buildJsonObject {
                    put("kind", kind)
                    putJsonArray("runs") {
                        runs.forEachIndexed { at, (text, style) ->
                            val start = if (at == 0) text.trimStart() else text
                            val trimmed = if (at == runs.lastIndex) start.trimEnd() else start
                            if (trimmed.isEmpty()) return@forEachIndexed
                            addJsonObject {
                                put("text", trimmed)
                                put("bold", style.bold)
                                put("italic", style.italic)
                            }
                        }
                    }
                }
        }

        private fun block(
            kind: String,
            url: String? = null,
        ) {
            blocks +=
                buildJsonObject {
                    put("kind", kind)
                    put("url", url)
                }
        }
    }
}
