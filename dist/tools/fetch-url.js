"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const cheerio_1 = require("cheerio");
const registry_js_1 = require("./registry.js");
(0, registry_js_1.registerTool)({
    name: "fetch_url",
    description: "Fetch a URL and extract its text content and links. Useful for reading documentation, web pages, or any online resource.",
    parameters: {
        type: "object",
        properties: {
            url: { type: "string", description: "URL to fetch" },
            maxLength: {
                type: "number",
                description: "Max characters of text to return (default 8000)",
            },
        },
        required: ["url"],
    },
    requiresApproval: true,
    async execute(params, _ctx) {
        const url = params.url;
        const maxLength = params.maxLength ?? 8000;
        try {
            const res = await fetch(url, {
                headers: { "User-Agent": "gianni-cli/1.0 (AI terminal assistant)" },
                signal: AbortSignal.timeout(15000),
            });
            if (!res.ok) {
                return { success: false, output: `HTTP ${res.status}: ${res.statusText}` };
            }
            const html = await res.text();
            const $ = (0, cheerio_1.load)(html);
            // remove noise
            $("script, style, noscript, nav, footer, header, aside, [role='navigation']").remove();
            const text = $("body").text().replace(/\s+/g, " ").trim().slice(0, maxLength);
            // extract links
            const links = [];
            $("a[href]").each((_, el) => {
                const href = $(el).attr("href") ?? "";
                if (href.startsWith("http") || href.startsWith("/")) {
                    try {
                        const abs = new URL(href, url).href;
                        if (!links.includes(abs))
                            links.push(abs);
                    }
                    catch { }
                }
            });
            const linkSection = links.length > 0
                ? `\n\n--- Links found (${links.slice(0, 20).length}) ---\n${links.slice(0, 20).join("\n")}`
                : "";
            return { success: true, output: text + linkSection };
        }
        catch (e) {
            const msg = e instanceof Error ? e.message : String(e);
            return { success: false, output: `Fetch error: ${msg}` };
        }
    },
});
