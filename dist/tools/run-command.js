"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
const child_process_1 = require("child_process");
const registry_js_1 = require("./registry.js");
(0, registry_js_1.registerTool)({
    name: "run_command",
    description: "Execute a shell command and return its stdout and stderr. Use for running scripts, checking processes, git commands, etc.",
    parameters: {
        type: "object",
        properties: {
            command: { type: "string", description: "Shell command to execute" },
        },
        required: ["command"],
    },
    requiresApproval: true,
    async execute(params, ctx) {
        const command = params.command;
        // shell: true is intentional — commands are AI-generated and user-approved before reaching here
        const result = (0, child_process_1.spawnSync)(command, {
            cwd: ctx.cwd,
            timeout: 30000,
            encoding: "utf-8",
            shell: true,
        });
        const stdout = result.stdout?.trim() ?? "";
        const stderr = result.stderr?.trim() ?? "";
        const output = [stdout, stderr].filter(Boolean).join("\n");
        if (result.error) {
            return { success: false, output: result.error.message };
        }
        if (result.status !== 0) {
            return { success: false, output: output || `Exit code ${result.status}` };
        }
        return { success: true, output: output || "(no output)" };
    },
});
