"use strict";
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
const fs_1 = __importDefault(require("fs"));
const path_1 = __importDefault(require("path"));
const registry_js_1 = require("./registry.js");
(0, registry_js_1.registerTool)({
    name: "write_file",
    description: "Create a new file or overwrite an existing one with the given content. Parent directories are created automatically.",
    parameters: {
        type: "object",
        properties: {
            path: { type: "string", description: "File path (relative to cwd or absolute)" },
            content: { type: "string", description: "Content to write" },
        },
        required: ["path", "content"],
    },
    requiresApproval: true,
    async execute(params, ctx) {
        const target = path_1.default.resolve(ctx.cwd, params.path);
        try {
            fs_1.default.mkdirSync(path_1.default.dirname(target), { recursive: true });
            fs_1.default.writeFileSync(target, params.content, "utf-8");
            return { success: true, output: `Written: ${target}` };
        }
        catch (e) {
            const msg = e instanceof Error ? e.message : String(e);
            return { success: false, output: `Error: ${msg}` };
        }
    },
});
