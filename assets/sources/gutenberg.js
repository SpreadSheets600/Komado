const HOME = "https://www.gutenberg.org";
const PER_PAGE = 25;
const SHORT = 400;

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

    async ask(path) {
        const answer = await this.client.get(HOME + path, this.getHeaders());
        if (answer.statusCode === 404) throw new Error("Project Gutenberg has no text of this book to read here.");
        if (answer.statusCode !== 200) throw new Error("Project Gutenberg answered with error " + answer.statusCode + ".");
        return answer.body;
    }

    async books(page, words, order = "") {
        const lang = this.source.lang.split("-")[0].toLowerCase();
        const query = encodeURIComponent(`l.${lang} ${words}`.trim());
        const from = (page - 1) * PER_PAGE + 1;
        const feed = new Document(await this.ask(`/ebooks/search.opds/?query=${query}&start_index=${from}${order}`));
        const list = feed.select("entry").flatMap((entry) => {
            const id = /ebooks\/(\d+)\.opds/.exec(entry.selectFirst("id").text)?.[1];
            const title = entry.selectFirst("title").text.trim();
            const name = lang === "en" ? title : title.replace(/ \([A-Z][a-z]+\)$/, "");
            return id ? [{ name, link: id, imageUrl: this.cover(id) }] : [];
        });
        return { list, hasNextPage: feed.select("link[rel=next]").length > 0 };
    }

    cover(id) {
        return `${HOME}/cache/epub/${id}/pg${id}.cover.medium.jpg`;
    }

    async getPopular(page) {
        return this.books(page, "", "&sort_order=downloads");
    }

    async getLatestUpdates(page) {
        return this.books(page, "", "&sort_order=release_date");
    }

    async search(query, page) {
        const words = query.replace(/[^\p{L}\p{N}]+/gu, " ").trim();
        return words ? this.books(page, words) : this.getPopular(page);
    }

    async getDetail(id) {
        const [feed, chapters] = await Promise.all([this.ask(`/ebooks/${id}.opds`), this.chapters(id)]);
        const entry = new Document(feed).selectFirst("entry");
        const about = entry.select("p").map((line) => line.text.trim()).find((line) => line.startsWith("Summary:"));
        const subjects = entry.select("category").filter((subject) => subject.attr("scheme").endsWith("LCSH"));
        const genre = subjects.map((subject) => subject.attr("term").split(" -- ")[0]);
        return {
            name: entry.selectFirst("title").text.trim(),
            imageUrl: this.cover(id),
            description: (about ?? "").replace(/^Summary:\s*/, "").replace(/\s*\(This is an auto[^)]*\)\s*$/, ""),
            author: entry.selectFirst("author name").text.trim().split(", ").reverse().join(" "),
            status: 1,
            genre: [...new Set(genre)].slice(0, 8),
            chapters: chapters.map(({ name }, ix) => ({ name: `Ch.${ix + 1} - ${name}`, url: `${id}#${ix}` })).reverse(),
        };
    }

    async chapters(id) {
        const page = await this.ask(`/cache/epub/${id}/pg${id}-images.html`);
        const book = page
            .replace(/^[\s\S]*?\*\*\* ?START OF[\s\S]*?\*\*\*/, "")
            .replace(/\*\*\* ?END OF[\s\S]*$/, "")
            .replace(/(<img[^>]*\ssrc=")(?!https?:)/g, `$1${HOME}/cache/epub/${id}/`);
        const starts = [...book.matchAll(/<h[1-3][\s>]/g)].map((heading) => heading.index);
        const found = [];
        let names = [];
        let kept = "";
        for (const [ix, start] of [0, ...starts].entries()) {
            const part = book.slice(start, starts[ix]);
            const heading = /^<h([1-3])[\s\S]*?<\/h\1>/.exec(part)?.[0] ?? "";
            const name = this.title(heading);
            if (/^(contents|table of contents|(list of )?illustrations)\b/i.test(name)) {
                names = [];
                kept = "";
                continue;
            }
            names.push(name);
            kept += part;
            if (this.words(part.slice(heading.length)).length < SHORT && ix < starts.length) continue;
            const title = names.filter(Boolean).slice(-2).join(" · ").slice(0, 120);
            found.push({ name: title || "Part " + (found.length + 1), html: kept });
            names = [];
            kept = "";
        }
        return found;
    }

    title(heading) {
        const name = this.words(heading).replace(/[[{](Pg|p\.)? ?[\divxlc]+[\]}]/gi, "").trim();
        return name.replace(/^.+?(?=\bchapter [ivxlc\d]+\b)/i, "");
    }

    words(html) {
        return html.replace(/<[^>]*>/g, " ").replace(/&nbsp;|&#160;/g, " ").replace(/&amp;/g, "&").replace(/\s+/g, " ").trim();
    }

    async getHtmlContent(name, url) {
        const [id, ix] = url.split("#");
        return (await this.chapters(id))[ix]?.html ?? "";
    }

    getFilterList() {
        return [];
    }
}
