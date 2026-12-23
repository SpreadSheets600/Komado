// A Mangayomi extension for the test site, using what real ones do: src/end_to_end.rs runs it.
const mangayomiSources = [{ "name": "Script", "langs": ["en"] }];

class DefaultExtension extends MProvider {
    constructor() {
        super();
        this.client = new Client();
    }
    getHeaders(url) {
        return { "X-Test-Source": "1", "Referer": this.source.baseUrl };
    }
    get kind() {
        return this.source.isManga ? "comics" : "anime";
    }
    async open(path) {
        const res = await this.client.get(this.source.baseUrl + path, this.getHeaders());
        if (res.statusCode !== 200) throw new Error(`HTTP ${res.statusCode}`);
        return res.body;
    }
    async search(query, page, filters) {
        const sort = filters[0].values[filters[0].state].value;
        const form = { "q": "Fixture & co" };
        const res = await this.client.post(`${this.source.baseUrl}/web/${this.kind}/search?sort=${sort}`, this.getHeaders(), form);
        const list = new Document(res.body).select("ul.found > li").map((row) => ({
            name: row.selectFirst("b").text,
            imageUrl: this.source.baseUrl + row.selectFirst("img").getSrc,
            link: row.selectFirst("a").getHref,
        }));
        return { list, hasNextPage: new Document(res.body).selectFirst(".next").attr("href") !== "" };
    }
    async getPopular(page) {
        return this.search("", page, this.getFilterList().map((filter) => ({ ...filter, state: 0 })));
    }
    async getDetail(url) {
        const doc = new Document(await this.open(`/web/${this.kind}${url}`));
        const rows = doc.select("ol > li > a").map((row) => ({ name: row.text, url: row.attr("href"), dateUpload: "1767225600000" }));
        return { name: doc.selectFirst("h1").text, description: doc.selectFirst("p.about").text, status: 0, genre: ["Action"], chapters: rows };
    }
    async getPageList(url) {
        const pages = JSON.parse(await this.open(`${url}/pages`)).pages;
        return Promise.all(pages.map(async ({ page }) => {
            const { image } = JSON.parse(await this.open(page));
            return { url: this.source.baseUrl + image, headers: { "Accept": "image/png" } };
        }));
    }
    async getVideoList(url) {
        const secret = cryptoHandler("/video/index.m3u8", "0123456789abcdef", "fedcba9876543210", true);
        const path = cryptoHandler(secret, "0123456789abcdef", "fedcba9876543210", false);
        const address = this.source.baseUrl + path;
        return [{ url: address, originalUrl: address, quality: new SharedPreferences().get("quality"), headers: this.getHeaders() }];
    }
    getFilterList() {
        return [{ type_name: "SelectFilter", name: "Sort", values: [{ type_name: "SelectOption", name: "Name", value: "name" }] }];
    }
    getSourcePreferences() {
        const entries = ["1080p", "720p"];
        return [{ key: "quality", listPreference: { title: "Quality", summary: "", valueIndex: 1, entries, entryValues: entries } }];
    }
}
