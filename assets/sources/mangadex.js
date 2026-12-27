const API = "https://api.mangadex.org";
const PER_PAGE = 24;
const CHAPTERS = 500;
const SHOWN = "contentRating[]=safe&contentRating[]=suggestive";
const COMPLETE = "&hasUnavailableChapters=0";

class DefaultExtension extends MProvider {
    constructor() {
        super();
        this.client = new Client();
    }

    get supportsLatest() {
        return true;
    }

    getHeaders() {
        return { "User-Agent": "Komado" };
    }

    get languages() {
        const own = this.source.lang.toLowerCase();
        const more = { es: ["es-la"], zh: ["zh-hk"] }[own] ?? [];
        return [own, ...more].map((lang) => "&translatedLanguage[]=" + lang).join("");
    }

    async ask(path) {
        const answer = await this.client.get(API + path, this.getHeaders());
        if (answer.statusCode === 429) throw new Error("MangaDex is busy. Try again in a minute.");
        if (answer.statusCode === 404) throw new Error("MangaDex does not have this any more.");
        if (answer.statusCode !== 200) throw new Error("MangaDex answered with error " + answer.statusCode + ".");
        return JSON.parse(answer.body);
    }

    async titles(page, order, more = "", wanted = "") {
        const languages = this.languages.replaceAll("translatedLanguage", "availableTranslatedLanguage");
        const found = await this.ask(
            `/manga?limit=${PER_PAGE}&offset=${(page - 1) * PER_PAGE}&order[${order}]=desc&includes[]=cover_art` +
            `&hasAvailableChapters=true&${SHOWN}${languages}${more}`,
        );
        const list = found.data.map((manga) => ({ name: this.name(manga, wanted), link: manga.id, imageUrl: this.cover(manga) }));
        return { list, hasNextPage: found.offset + found.data.length < found.total };
    }

    name({ attributes }, wanted = "") {
        const plain = (text) => text.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
        const names = [attributes.title, ...attributes.altTitles].flatMap((title) => Object.values(title));
        const asked = plain(wanted) && names.find((name) => plain(name) === plain(wanted));
        const english = attributes.altTitles.find((title) => title.en)?.en;
        return asked || (attributes.title.en ?? english ?? names[0]);
    }

    cover(manga) {
        const file = manga.relationships.find((related) => related.type === "cover_art")?.attributes?.fileName;
        return file && `https://uploads.mangadex.org/covers/${manga.id}/${file}.512.jpg`;
    }

    async getPopular(page) {
        return this.titles(page, "followedCount", COMPLETE);
    }

    async getLatestUpdates(page) {
        return this.titles(page, "latestUploadedChapter", COMPLETE);
    }

    async search(query, page) {
        return query ? this.titles(page, "relevance", "&title=" + encodeURIComponent(query), query) : this.getPopular(page);
    }

    async getDetail(id) {
        const [{ data: manga }, chapters] = await Promise.all([
            this.ask(`/manga/${id}?includes[]=cover_art&includes[]=author&includes[]=artist`),
            this.chapters(id),
        ]);
        const { attributes, relationships } = manga;
        const people = (type) => relationships.filter((related) => related.type === type).map((related) => related.attributes?.name);
        const about = attributes.description;
        return {
            name: this.name(manga),
            imageUrl: this.cover(manga),
            description: about[this.source.lang.toLowerCase()] ?? about.en ?? "",
            author: people("author").join(", "),
            artist: people("artist").join(", "),
            status: { ongoing: 0, completed: 1, hiatus: 2, cancelled: 3 }[attributes.status],
            genre: attributes.tags.map((tag) => tag.attributes.name.en),
            chapters,
        };
    }

    async chapters(id) {
        const all = [];
        for (let total = 1; all.length < total;) {
            const found = await this.ask(
                `/manga/${id}/feed?limit=${CHAPTERS}&offset=${all.length}&order[volume]=desc&order[chapter]=desc` +
                `&includes[]=scanlation_group&includeExternalUrl=0&includeEmptyPages=0&includeFuturePublishAt=0&${SHOWN}${this.languages}`,
            );
            all.push(...found.data);
            total = found.data.length ? found.total : 0;
        }
        return all.map(({ id, attributes, relationships }) => {
            const number = [attributes.volume && "Vol." + attributes.volume, attributes.chapter && "Ch." + attributes.chapter];
            const name = [number.filter(Boolean).join(" "), attributes.title].filter(Boolean).join(" - ");
            const groups = relationships.filter((related) => related.type === "scanlation_group");
            return {
                url: id,
                name: name || "Oneshot",
                scanlator: groups.map((group) => group.attributes?.name).filter(Boolean).join(", "),
                dateUpload: String(Date.parse(attributes.readableAt)),
            };
        });
    }

    async getPageList(id) {
        const { baseUrl, chapter } = await this.ask("/at-home/server/" + id);
        return chapter.data.map((file) => ({ url: `${baseUrl}/data/${chapter.hash}/${file}` }));
    }

    getFilterList() {
        return [];
    }
}
