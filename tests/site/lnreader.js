// An LNReader plugin for the test site, as their build leaves them: src/end_to_end.rs runs it.
"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const { fetchApi, fetchText } = require("@libs/fetch");
const { load } = require("cheerio");
const { storage } = require("@libs/storage");
const { FilterTypes } = require("@libs/filterInputs");

class Fixture {
    constructor() {
        this.id = "fixture.novels";
        this.name = "Pages";
        this.site = "http://fixture.test:8799";
        this.version = "1.0.0";
        this.filters = {
            sort: { label: "Sort", type: FilterTypes.Picker, value: "name", options: [{ label: "Name", value: "name" }, { label: "New", value: "new" }] },
        };
        this.pluginSettings = { signed: { label: "End with a note", type: "Switch", value: false } };
    }
    headers = { "X-Test-Source": "1" };
    imageRequestInit = { headers: this.headers };
    async popularNovels(page, { showLatestNovels, filters }) {
        const url = new URL("/web/novel/search", this.site);
        url.searchParams.set("sort", showLatestNovels ? "new" : filters.sort.value);
        const signal = AbortSignal.timeout(60000);
        const $ = load(await fetchApi(url.href, { headers: this.headers, signal }).then((res) => res.text()));
        return page > 1 ? [] : $("ul.found > li").map((_, row) => ({
            name: $(row).find("b").text(),
            path: $(row).find("a").attr("href"),
            cover: this.site + $(row).find("img").attr("data-src"),
        })).get();
    }
    searchNovels(query, page) {
        return this.popularNovels(page, { filters: this.filters });
    }
    async parseNovel(path) {
        const $ = load(await fetchText(this.site + "/web/novel" + path, { headers: this.headers }));
        const chapters = $("ol > li > a").map((_, row) => ({ name: $(row).text(), path: $(row).attr("href"), releaseTime: "2026-01-01" })).get();
        return { path, name: $("h1").text(), summary: $("p.about").text(), status: "Ongoing", genres: "Action, Drama", chapters: chapters.reverse() };
    }
    async parseChapter(path) {
        const note = storage.get("signed") ? "<p>The end.</p>" : "";
        return (await fetchText(this.site + "/web/novel" + path, { headers: this.headers })) + note;
    }
}
exports.default = new Fixture();
