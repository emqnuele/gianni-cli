"use strict";
var __importDefault = (this && this.__importDefault) || function (mod) {
    return (mod && mod.__esModule) ? mod : { "default": mod };
};
Object.defineProperty(exports, "__esModule", { value: true });
const fs_1 = __importDefault(require("fs"));
const path_1 = __importDefault(require("path"));
const registry_js_1 = require("./registry.js");
(0, registry_js_1.registerTool)({
    name: "read_file",
    description: "Read the contents of a file or list the contents of a directory. Use this to inspect files in the user's project.",
    parameters: {
        type: "object",
        properties: {
            path: {
                type: "string",
                description: "File or directory path (relative to cwd or absolute)",
            },
        },
        required: ["path"],
    },
    requiresApproval: false,
    async execute(params, ctx) {
        const target = path_1.default.resolve(ctx.cwd, params.path);
        try {
            const stat = fs_1.default.statSync(target);
            if (stat.isDirectory()) {
                const entries = fs_1.default.readdirSync(target, { withFileTypes: true });
                const output = entries
                    .map((e) => `${e.isDirectory() ? "📁" : "📄"} ${e.name}`)
                    .join("\n");
                return { success: true, output };
            }
            const content = fs_1.default.readFileSync(target, "utf-8");
            return { success: true, output: content };
        }
        catch (e) {
            const msg = e instanceof Error ? e.message : String(e);
            return { success: false, output: `Error: ${msg}` };
        }
    },
});
