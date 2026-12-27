const KITSU = "https://kitsu.io/api/edge";
const EMBED = "https://embed.vidrift.net";
const PER_PAGE = 20;
const AGENT = "Komado";

class DefaultExtension extends MProvider {
    constructor() {
        super();
        this.client = new Client();
    }

    get supportsLatest() {
        return true;
    }

    getHeaders() {
        return { "User-Agent": AGENT, "Accept": "application/vnd.api+json" };
    }

    address(key, fallback) {
        try {
            const raw = String(new SharedPreferences().get(key) ?? "").trim().replace(/\/+$/, "");
            return raw.startsWith("https://") || raw.startsWith("http://") ? raw : fallback;
        } catch {
            return fallback;
        }
    }

    get kitsu() {
        return this.address("kitsuUrl", KITSU);
    }

    get embed() {
        return this.address("embedUrl", EMBED);
    }

    async ask(path) {
        const answer = await this.client.get(this.kitsu + path, this.getHeaders());
        if (answer.statusCode === 429) throw new Error("Kitsu is busy. Try again in a minute.");
        if (answer.statusCode !== 200) throw new Error("Kitsu answered with error " + answer.statusCode + ".");
        return JSON.parse(answer.body);
    }

    name(anime) {
        const attributes = anime.attributes || {};
        const titles = attributes.titles || {};
        return titles.en_us || titles.en || attributes.canonicalTitle || titles.en_jp || titles.ja_jp || "";
    }

    cover(anime) {
        const images = (anime.attributes || {}).posterImage || {};
        return images.large || images.original || images.medium || images.small || "";
    }

    async titles(page, more = "") {
        const offset = (page - 1) * PER_PAGE;
        const found = await this.ask(`/anime?page[limit]=${PER_PAGE}&page[offset]=${offset}${more}`);
        const list = (found.data || []).map((anime) => ({
            name: this.name(anime),
            link: String(anime.id),
            imageUrl: this.cover(anime),
        }));
        return { list, hasNextPage: Boolean(found.links?.next) };
    }

    async getPopular(page) {
        return this.titles(page, "&sort=-userCount");
    }

    async getLatestUpdates(page) {
        return this.titles(page, "&filter[status]=current&sort=-startDate");
    }

    async search(query, page) {
        const words = (query || "").trim();
        return words ? this.titles(page, "&filter[text]=" + encodeURIComponent(words)) : this.getPopular(page);
    }

    async episodeTotal(id) {
        const found = await this.ask(`/anime/${encodeURIComponent(id)}/episodes?page[limit]=1`);
        return Number(found.meta?.count || 0);
    }

    async getDetail(id) {
        const found = await this.ask(`/anime/${encodeURIComponent(id)}?include=mappings,categories`);
        const anime = found.data;
        if (!anime) throw new Error("Kitsu does not know this title.");
        const attributes = anime.attributes || {};
        const included = found.included || [];
        const mapping = included.find((row) => row.type === "mappings" && row.attributes?.externalSite === "anilist/anime");
        if (!mapping) throw new Error("VidRift does not list this title.");
        const source = String(mapping.attributes.externalId);
        let total = Number(attributes.episodeCount || 0);
        if (!attributes.episodeCount) total = await this.episodeTotal(anime.id);
        const episodes = [];
        for (let number = total; number >= 1; number--) {
            episodes.push({ name: `Episode ${number}`, url: `${source}/${number}` });
        }
        const statuses = { current: 0, finished: 1, tba: 4, unreleased: 4, upcoming: 4 };
        const about = attributes.synopsis || attributes.description || "";
        return {
            name: this.name(anime),
            imageUrl: this.cover(anime),
            description: about ? new Document(String(about)).text.trim() : "",
            author: "",
            artist: "",
            status: statuses[attributes.status] ?? 0,
            genre: included
                .filter((row) => row.type === "categories")
                .map((row) => row.attributes?.title)
                .filter(Boolean),
            episodes,
        };
    }

    trackUrl(url) {
        if (!url) return "";
        if (url.startsWith("http://") || url.startsWith("https://")) return url;
        if (url.startsWith("//")) return "https:" + url;
        if (url.startsWith("/")) return this.embed + url;
        return url;
    }

    async getVideoList(url) {
        const at = url.indexOf("/");
        const id = url.slice(0, at);
        const episode = url.slice(at + 1);
        const embed = this.embed;
        const page = `${embed}/embed/anilist/${encodeURIComponent(id)}/${encodeURIComponent(episode)}`;
        const answer = await this.client.get(page, { "User-Agent": AGENT });
        if (answer.statusCode === 429) throw new Error("VidRift is busy. Try again in a minute.");
        if (answer.statusCode === 404) throw new Error("VidRift does not have this episode yet.");
        if (answer.statusCode !== 200) throw new Error("VidRift answered with error " + answer.statusCode + ".");
        const found = answer.body.match(/var embedMeta = (\{[\s\S]*?\});/);
        if (!found) throw new Error("VidRift did not show a player for this episode.");
        const meta = JSON.parse(found[1]);
        const source = meta.bigbangUrl || meta.bigbangFallback || meta.bigbangLast;
        if (!source) throw new Error("VidRift has no video for this episode yet.");
        const subtitles = (meta.bigbangSubtitles || [])
            .filter((track) => track && track.url)
            .map((track) => ({ file: this.trackUrl(track.url), label: track.label || track.lang || "Subtitles" }));
        return [{
            url: source,
            originalUrl: source,
            quality: "Auto",
            headers: { "User-Agent": AGENT, "Referer": embed + "/" },
            subtitles,
        }];
    }

    getFilterList() {
        return [];
    }

    getSourcePreferences() {
        return [
            {
                key: "embedUrl",
                editTextPreference: {
                    title: "Embed address",
                    summary: "Default: " + EMBED + ". Leave empty to reset.",
                    value: "",
                },
            },
            {
                key: "kitsuUrl",
                editTextPreference: {
                    title: "Catalog address",
                    summary: "Default: " + KITSU + ". Leave empty to reset.",
                    value: "",
                },
            },
        ];
    }
}
