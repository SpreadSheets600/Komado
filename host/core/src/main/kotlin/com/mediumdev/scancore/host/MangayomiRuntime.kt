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
        get(key) {
            const setting = settings().find((setting) => setting.key === key);
            if (!setting) throw new Error("No setting is called " + key);
            return setting.value;
        }
        getString(key, fallback) {
            return host("saved", key) ?? fallback;
        }
        setString(key, value) {
            host("save", key, String(value));
        }
    }

    // The extension's settings, with what was chosen in the app or its own defaults.
    const settings = () =>
        __extension.getSourcePreferences().map(({ key, id, sourceId, ...kinds }) => {
            const [kind, own] = Object.entries(kinds).find(([, own]) => own != null);
            const type = { listPreference: "list", multiSelectListPreference: "multiselect", editTextPreference: "text" }[kind] ?? "switch";
            const chosen = host("saved", "setting." + key);
            const first = type === "list" ? own.entryValues?.[own.valueIndex ?? 0] : own.values ?? own.value;
            return {
                key, type, title: own.title, summary: own.summary,
                entries: own.entries ?? [], values: own.entryValues ?? [],
                value: chosen == null ? first ?? null : JSON.parse(chosen),
            };
        });

    // Its filters as the app has them (Codec.filters).
    const filterTypes = {
        HeaderFilter: "header", SelectFilter: "select", TextFilter: "text", CheckBox: "checkbox",
        TriState: "tristate", SortFilter: "sort", GroupFilter: "group",
    };
    const sheet = (filters) => filters.map((filter) => {
        const type = filterTypes[filter.type_name] ?? "separator";
        const own = { type, name: filter.name ?? "" };
        if (type === "group") return { ...own, filters: sheet(filter.state) };
        return { ...own, state: filter.state ?? null, values: (filter.values ?? []).map((value) => value.name) };
    });
    const chosen = (filters, sheet) => filters.map((filter, at) => {
        const given = sheet?.[at];
        if (!given) return filter;
        return { ...filter, state: Array.isArray(filter.state) ? chosen(filter.state, given.filters) : given.state ?? filter.state };
    });

    const missing = (name) => { throw new Error(name + " not implemented"); };
    class MProvider {
        get source() {
            return __source;
        }
        get supportsLatest() {
            return missing("supportsLatest");
        }
        __filters() {
            const untouched = {
                SelectFilter: 0, TriState: 0, CheckBox: false, TextFilter: "", SortFilter: { index: 0, ascending: false }, GroupFilter: [],
            };
            const fill = (filters) => filters.map((filter) => {
                const state = filter.state ?? untouched[filter.type_name];
                return { ...filter, state: Array.isArray(state) ? fill(state) : state };
            });
            // Many extensions have none, and say so by throwing.
            try {
                return fill(this.getFilterList());
            } catch {
                return [];
            }
        }
        __sheet() {
            return sheet(this.__filters());
        }
        async __search(query, page, states) {
            return this.search(query, page, chosen(this.__filters(), states));
        }
        __settings() {
            try {
                return settings();
            } catch {
                return [];
            }
        }
        // As in Mangayomi, unless it says otherwise.
        __latest() {
            try {
                return this.supportsLatest !== false;
            } catch {
                return true;
            }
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
