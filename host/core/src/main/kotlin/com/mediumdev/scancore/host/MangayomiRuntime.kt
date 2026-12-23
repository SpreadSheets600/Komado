package com.mediumdev.scancore.host

// What Mangayomi gives its extensions, as their guide describes it, on top of
// Kotlin's __host (answers at once), __fetch and __wait. Everything goes
// between them as JSON text. A script may replace any of it.
// Not here: its web view and its ready-made video extractors.
internal const val MANGAYOMI_RUNTIME = """
(() => {
    const host = (...request) => JSON.parse(__host(JSON.stringify(request)));

    const find = (element, how, what) => host("find", element.key, how, what).map((key) => new Element(key));
    // Scripts read missing elements without checking: everything about them is empty.
    const first = (element, how, what) => find(element, how, what)[0] ?? new Element(null);

    class Element {
        constructor(key) {
            this.key = key;
        }
        select(selector) {
            return find(this, "select", selector);
        }
        selectFirst(selector) {
            return first(this, "select", selector);
        }
        getElementsByTagName(name) {
            return find(this, "getElementsByTagName", name);
        }
        getElementsByClassName(name) {
            return find(this, "getElementsByClassName", name);
        }
        get children() {
            return find(this, "children");
        }
        attr(name) {
            return host("attr", this.key, name);
        }
        hasAttr(name) {
            return host("hasAttr", this.key, name);
        }
    }
    const getters = (names, read) => names.forEach((name) =>
        Object.defineProperty(Element.prototype, name, { configurable: true, get() { return read(this, name); } }));
    getters(["parent", "nextElementSibling", "previousElementSibling"], first);
    getters(
        ["text", "innerHtml", "outerHtml", "className", "localName", "getHref", "getSrc", "getImg", "getDataSrc"],
        (element, name) => host("read", element.key, name),
    );

    class Document extends Element {
        constructor(html) {
            super(host("parse", String(html ?? "")));
            this.html = html;
        }
        get body() {
            return first(this, "select", "body");
        }
        get head() {
            return first(this, "select", "head");
        }
        get documentElement() {
            return first(this, "select", "html");
        }
        getElementById(id) {
            return first(this, "getElementById", id);
        }
    }

    class Client {
        constructor(options) {
            this.options = options;
        }
    }
    const send = async (method, url, headers, body) => {
        const sent = Object.entries(headers ?? {}).map(([name, value]) => [name, String(value)]);
        let type = sent.find(([name]) => name.toLowerCase() === "content-type")?.[1] ?? null;
        let text = null;
        if (body != null) {
            if (type?.includes("application/json")) {
                text = JSON.stringify(body);
            } else if (typeof body === "string") {
                text = body;
            } else {
                text = Object.entries(body).map((pair) => pair.map(encodeURIComponent).join("=")).join("&");
                type ??= "application/x-www-form-urlencoded";
            }
        }
        const answer = JSON.parse(await __fetch(JSON.stringify([method, url, sent, type, text])));
        if (answer.error) throw new Error(answer.error);
        return answer;
    };
    for (const method of ["get", "head"]) {
        Client.prototype[method] = (url, headers) => send(method.toUpperCase(), url, headers);
    }
    for (const method of ["post", "put", "delete", "patch"]) {
        Client.prototype[method] = (url, headers, body) => send(method.toUpperCase(), url, headers, body);
    }

    class SharedPreferences {
        // shortcut: always the extension's own default, until the app has a screen for these settings.
        get(key) {
            const setting = __extension.getSourcePreferences().find((setting) => setting.key === key);
            if (!setting) throw new Error("No setting is called " + key);
            const { key: _, id, sourceId, ...kinds } = setting;
            const value = Object.values(kinds).find((kind) => kind != null);
            return value.entryValues && value.valueIndex != null ? value.entryValues[value.valueIndex] : value.values ?? value.value;
        }
        getString(key, fallback) {
            return host("saved", key) ?? fallback;
        }
        setString(key, value) {
            host("save", key, String(value));
        }
    }

    const missing = (name) => { throw new Error(name + " not implemented"); };
    class MProvider {
        get source() {
            return __source;
        }
        get supportsLatest() {
            return missing("supportsLatest");
        }
        // Searching for a title leaves every filter as it was.
        async __search(query, page) {
            const untouched = {
                SelectFilter: 0, TriState: 0, CheckBox: false, TextFilter: "", SortFilter: { index: 0, ascending: false }, GroupFilter: [],
            };
            const fill = (filters) => filters.map((filter) => {
                const state = filter.state ?? untouched[filter.type_name];
                return { ...filter, state: Array.isArray(state) ? fill(state) : state };
            });
            let filters = [];
            try {
                filters = fill(this.getFilterList());
            } catch {}
            return this.search(query, page, filters);
        }
    }
    for (const name of [
        "getHeaders", "getPopular", "getLatestUpdates", "search", "getDetail", "getPageList", "getVideoList", "getFilterList", "getSourcePreferences",
    ]) {
        MProvider.prototype[name] = () => missing(name);
    }

    const strings = {
        substringAfter(mark) {
            const at = this.indexOf(mark);
            return at < 0 ? String(this) : this.slice(at + mark.length);
        },
        substringAfterLast(mark) {
            return this.split(mark).pop();
        },
        substringBefore(mark) {
            const at = this.indexOf(mark);
            return at < 0 ? String(this) : this.slice(0, at);
        },
        substringBeforeLast(mark) {
            const at = this.lastIndexOf(mark);
            return at < 0 ? String(this) : this.slice(0, at);
        },
        substringBetween(left, right) {
            const from = this.indexOf(left);
            const to = from < 0 ? -1 : this.indexOf(right, from + left.length);
            return to < 0 ? "" : this.slice(from + left.length, to);
        },
    };
    for (const [name, value] of Object.entries(strings)) {
        Object.defineProperty(String.prototype, name, { value, configurable: true, writable: true });
    }

    // Packed scripts unpack themselves once they are not passed to eval.
    const unpacked = (text) => [...String(text).matchAll(/eval(\(function\(p,\s*a,\s*c,\s*k,\s*e,\s*[rd]\)[\s\S]*?\.split\(['"]\|['"]\)[^)]*\)\))/g)]
        .map((found) => (0, eval)(found[1]));
    const log = (...parts) =>
        host("log", parts.map((part) => part instanceof Error ? part.message : JSON.stringify(part)).join(" "));

    const all = {
        Element, Document, Client, SharedPreferences, MProvider,
        console: { log, info: log, debug: log, warn: log, error: log },
        setTimeout: (run, ms) => void __wait(Math.max(0, Number(ms) || 0)).then(run),
        atob: (text) => host("atob", String(text)),
        btoa: (text) => host("btoa", String(text)),
        cryptoHandler: (text, iv, key, encrypt) => host("aes", text, iv, key, encrypt),
        encryptAESCryptoJS: (text, passphrase) => host("cryptoJs", text, passphrase, true),
        decryptAESCryptoJS: (text, passphrase) => host("cryptoJs", text, passphrase, false),
        unpackJs: (text) => unpacked(text)[0] ?? "",
        unpackJsAndCombine: (text) => unpacked(text).join(" "),
    };
    for (const [name, value] of Object.entries(all)) globalThis[name] ??= value;
})();
"""
