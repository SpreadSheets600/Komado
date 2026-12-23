// Between the host (Novels.kt), the runtime (runtime.js) and a plugin.
globalThis.self = globalThis.window = globalThis;

// The runtime's way to the host, on top of __host (answers at once), __fetch and __wait.
globalThis.__native = (() => {
    const host = (...request) => JSON.parse(__host(JSON.stringify(request)));
    const bytes = (text) => Uint8Array.from(text, (c) => c.charCodeAt(0)).buffer;
    const latin = (buffer) => {
        let text = "";
        for (const byte of new Uint8Array(buffer)) text += String.fromCharCode(byte);
        return text;
    };
    let last = 0;
    return {
        setTimeout(ms) {
            const id = ++last;
            __wait(id, ms).then((due) => due && __fireTimer(id));
            return id;
        },
        clearTimeout: (id) => host("stop", id),
        fetch(url, method, headers, kind, data, encoding) {
            const id = ++last;
            const body = kind === "bytes" ? latin(data) : data;
            __fetch(JSON.stringify([id, url, method, headers, kind, body, encoding])).then((text) => {
                const answer = JSON.parse(text);
                __fetchDone(id, { ...answer, id }, answer.error);
            });
            return id;
        },
        abortFetch() {},
        bytes: (id) => bytes(host("bytes", id)),
        parseUrl: (url, base) => host("url", url, base),
        storageGet: (key) => host("get", key),
        storageSet: (key, value) => host("set", key, value),
        storageKeys: () => host("keys"),
        storageClear: () => host("clear"),
        utf8Encode: (text) => bytes(unescape(encodeURIComponent(text))),
        decode: (buffer, encoding) => host("decode", latin(buffer), encoding),
        atob: (text) => host("atob", text),
        btoa: (text) => host("btoa", text),
        btoaBytes: (buffer) => host("btoa", latin(buffer)),
    };
})();

// What the host asks of a plugin (__plugin), with filters and settings as Mihon's extensions have them.
globalThis.__novels = (() => {
    const labels = (filter) => filter.options.map((option) => option.label);
    const group = (type, stateOf) => (filter) => ({
        type: "group",
        filters: filter.options.map(({ label, value }) => ({ type, name: label, state: stateOf(filter.value, value) })),
    });
    const picked = (filter, sheet, state) =>
        filter.options.filter((_, at) => sheet.filters[at]?.state === state).map((option) => option.value);
    // By LNReader's names for them: how each is shown, and what the plugin gets for what was chosen.
    const kinds = {
        Picker: [
            (filter) => ({
                type: "select",
                values: labels(filter),
                state: Math.max(0, filter.options.findIndex((option) => option.value === filter.value)),
            }),
            (filter, sheet) => (filter.options[sheet.state] ?? filter).value,
        ],
        Text: [(filter) => ({ type: "text", state: filter.value ?? "" }), (_, sheet) => sheet.state],
        MultiText: [
            (filter) => ({ type: "text", state: (filter.value ?? []).join(", ") }),
            (_, sheet) => sheet.state.split(",").map((part) => part.trim()).filter(Boolean),
        ],
        Switch: [(filter) => ({ type: "checkbox", state: !!filter.value }), (_, sheet) => sheet.state],
        Checkbox: [
            group("checkbox", (chosen, value) => (chosen ?? []).includes(value)),
            (filter, sheet) => picked(filter, sheet, true),
        ],
        XCheckbox: [
            group("tristate", (chosen, value) => (chosen?.include?.includes(value) ? 1 : chosen?.exclude?.includes(value) ? 2 : 0)),
            (filter, sheet) => ({ include: picked(filter, sheet, 1), exclude: picked(filter, sheet, 2) }),
        ],
    };
    const shown = () => Object.entries(__plugin.filters ?? {}).filter(([, filter]) => filter.type in kinds);
    const chapters = (rows) =>
        (rows ?? []).filter((row) => row.path).map((row) => ({
            url: String(row.path),
            name: String(row.name ?? ""),
            number: Number.isFinite(row.chapterNumber) ? row.chapterNumber : -1,
            uploaded: Date.parse(row.releaseTime) || 0,
        }));
    const settings = { Switch: "switch", Select: "list", CheckboxGroup: "multiselect" };
    return {
        // Plugins read their filters unchecked, so they always get all of them.
        list(page, latest, sheet) {
            const filters = { ...__plugin.filters };
            shown().forEach(([key, filter], at) => {
                if (sheet[at]) filters[key] = { ...filter, value: kinds[filter.type][1](filter, sheet[at]) };
            });
            return __plugin.popularNovels(page, { showLatestNovels: latest, filters });
        },
        search: (query, page) => __plugin.searchNovels(query, page),
        async novel(path, wantsChapters) {
            const novel = await __plugin.parseNovel(path);
            const found = chapters(novel.chapters);
            // Long ones list their chapters in pages.
            if (wantsChapters && novel.totalPages > 1 && __plugin.parsePage) {
                for (let page = found.length ? 2 : 1; page <= Math.min(novel.totalPages, 300); page++) {
                    found.push(...chapters((await __plugin.parsePage(path, String(page))).chapters));
                }
            }
            return { ...novel, chapters: found };
        },
        chapter: (path) => __plugin.parseChapter(path),
        // What the site wants with requests for pictures.
        images: () => __plugin.imageRequestInit?.headers ?? {},
        filters: () => shown().map(([key, filter]) => ({ name: filter.label ?? key, ...kinds[filter.type][0](filter) })),
        preferences: () =>
            Object.entries(__plugin.pluginSettings ?? {}).map(([key, setting]) => {
                const saved = __native.storageGet(key);
                return {
                    key,
                    title: setting.label ?? key,
                    type: settings[setting.type] ?? "text",
                    value: (saved ? JSON.parse(saved).value : null) ?? setting.value ?? null,
                    entries: (setting.options ?? []).map((option) => option.label),
                    values: (setting.options ?? []).map((option) => option.value),
                };
            }),
    };
})();
