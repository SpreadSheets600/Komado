const HOME = "https://archive.org";
const PER_PAGE = 24;
const SHELF = "mediatype:movies AND collection:(classic_cartoons OR more_animation) AND licenseurl:* AND publicdate:[2000-01-01 TO 2012-12-31]";
const VIDEO = /\.(mp4|m4v|mkv|webm|ogv|mpe?g|avi)$/i;

class DefaultExtension extends MProvider {
    constructor() {
        super();
        this.client = new Client();
    }

    get supportsLatest() {
        return false;
    }

    getHeaders() {
        return { "User-Agent": "Komado" };
    }

    async ask(path) {
        const answer = await this.client.get(HOME + path, this.getHeaders());
        if (answer.statusCode !== 200) throw new Error("The Internet Archive answered with error " + answer.statusCode + ".");
        return JSON.parse(answer.body);
    }

    async films(page, more = "") {
        const query = encodeURIComponent(SHELF + more);
        const found = await this.ask(
            `/advancedsearch.php?q=${query}&fl[]=identifier&fl[]=title&sort[]=downloads+desc&rows=${PER_PAGE}&page=${page}&output=json`,
        );
        const { docs, numFound, start } = found.response;
        const list = docs.map(({ identifier, title }) => ({ name: title, link: identifier, imageUrl: this.cover(identifier) }));
        return { list, hasNextPage: start + docs.length < numFound };
    }

    cover(id) {
        return `${HOME}/services/img/${id}`;
    }

    async getPopular(page) {
        return this.films(page);
    }

    async search(query, page) {
        const words = query.toLowerCase().match(/[\p{L}\p{N}]+/gu);
        return words ? this.films(page, ` AND title:(${words.join(" AND ")})`) : this.getPopular(page);
    }

    async item(id) {
        const { metadata, files } = await this.ask("/metadata/" + id);
        if (!metadata) throw new Error("The Internet Archive does not have this any more.");
        const films = new Map();
        for (const file of files.filter(({ name, private: closed }) => VIDEO.test(name) && closed !== "true")) {
            const film = file.source === "derivative" ? file.original : file.name;
            films.set(film, [...(films.get(film) ?? []), file]);
        }
        return { metadata, films };
    }

    async getDetail(id) {
        const { metadata, films } = await this.item(id);
        const all = (value) => [value ?? []].flat();
        const names = [...films.keys()].sort((a, b) => a.localeCompare(b, "en", { numeric: true }));
        const episodes = names.map((film, ix) => {
            const title = films.get(film).find((file) => file.title)?.title ?? film.replace(/^.*\/|\.\w+$/g, "").replace(/_/g, " ");
            return { name: names.length > 1 ? `Episode ${ix + 1} - ${title}` : metadata.title, url: `${id}/${film}` };
        });
        return {
            name: metadata.title,
            imageUrl: this.cover(id),
            description: new Document(all(metadata.description).join("<br>")).text.trim(),
            author: all(metadata.creator).join(", "),
            status: 1,
            genre: all(metadata.subject).flatMap((subject) => subject.split(";")).map((subject) => subject.trim()).slice(0, 8),
            episodes: episodes.reverse(),
        };
    }

    async getVideoList(url) {
        const at = url.indexOf("/");
        const { films } = await this.item(url.slice(0, at));
        const files = films.get(url.slice(at + 1)) ?? [];
        const mp4 = ({ name }) => /\.(mp4|m4v)$/i.test(name);
        const rank = (file) => (mp4(file) ? 10_000 : 0) + Number(file.height ?? 0);
        return files.sort((a, b) => rank(b) - rank(a)).map((file) => {
            const address = `${HOME}/download/${url.slice(0, at)}/${file.name.split("/").map(encodeURIComponent).join("/")}`;
            return { url: address, originalUrl: address, quality: [file.height && file.height + "p", file.format].filter(Boolean).join(" ") };
        });
    }

    getFilterList() {
        return [];
    }
}
