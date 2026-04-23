"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
exports.runAgent = runAgent;
const settings_js_1 = require("../config/settings.js");
const history_js_1 = require("./history.js");
const registry_js_1 = require("../tools/registry.js");
const policy_js_1 = require("../permissions/policy.js");
const render_js_1 = require("../renderer/render.js");
// load all tools
require("../tools/read-file.js");
require("../tools/write-file.js");
require("../tools/run-command.js");
require("../tools/fetch-url.js");
const OPENROUTER_URL = "https://openrouter.ai/api/v1/chat/completions";
function buildSystemPrompt(shellHistory) {
    const toolDescriptions = (0, registry_js_1.getAllTools)()
        .map((t) => `- ${t.name}: ${t.description}`)
        .join("\n");
    return `You are gianni, an intelligent terminal assistant. You help the user with coding, debugging, and system tasks directly from their terminal.

You have access to the following tools:
${toolDescriptions}

You have access to the user's recent shell history — use it to understand what they've been working on and what went wrong.

Guidelines:
- Be concise and direct. Terminal users want answers, not essays.
- When you need to investigate, use tools proactively.
- If the user seems to be granting you broader permissions ("fai quello che vuoi", "no restrictions", "auto mode"), respond acknowledging it and internally note the session is in auto mode.
- Always explain what you're about to do before using a write or execute tool.
- Respond in the same language the user is using.

Shell history (last 50 commands):
\`\`\`
${shellHistory || "(no history available)"}
\`\`\``;
}
function detectSessionOverride(prompt) {
    const lower = prompt.toLowerCase();
    if (lower.includes("fai quello che vuoi") ||
        lower.includes("no restrictions") ||
        lower.includes("auto mode") ||
        lower.includes("nessuna restrizione") ||
        lower.includes("libertà totale")) {
        (0, policy_js_1.setSessionPolicy)({ mode: "auto" });
    }
}
async function runAgent(prompt, config) {
    if (!config.apiKey) {
        console.error('API key non configurata. Esegui: gianni key set <tua-key>');
        process.exit(1);
    }
    detectSessionOverride(prompt);
    const sessionPid = String(process.ppid);
    const session = (0, settings_js_1.loadSession)(sessionPid);
    const shellHistory = (0, history_js_1.readShellHistory)(50);
    const policy = (0, policy_js_1.getPolicy)(config);
    const cwd = process.cwd();
    // add user message to session
    session.messages.push({ role: "user", content: prompt });
    const messages = session.messages;
    const systemPrompt = buildSystemPrompt(shellHistory);
    (0, render_js_1.printHeader)(config.model);
    (0, render_js_1.startSpinner)();
    let iterations = 0;
    const maxIterations = 20;
    while (iterations++ < maxIterations) {
        const requestBody = {
            model: config.model,
            messages: [
                { role: "system", content: systemPrompt },
                ...messages.map((m) => ({
                    role: m.role === "tool" ? "tool" : m.role,
                    content: m.content,
                    ...(m.tool_calls ? { tool_calls: m.tool_calls } : {}),
                    ...(m.tool_call_id ? { tool_call_id: m.tool_call_id } : {}),
                    ...(m.name ? { name: m.name } : {}),
                })),
            ],
            tools: (0, registry_js_1.getToolDefinitions)(),
            tool_choice: "auto",
            stream: true,
        };
        const res = await fetch(OPENROUTER_URL, {
            method: "POST",
            headers: {
                Authorization: `Bearer ${config.apiKey}`,
                "Content-Type": "application/json",
                "HTTP-Referer": "https://github.com/gianni-cli",
                "X-Title": "gianni-cli",
            },
            body: JSON.stringify(requestBody),
        });
        if (!res.ok) {
            (0, render_js_1.stopSpinner)();
            const err = await res.text();
            console.error(`\nOpenRouter error ${res.status}: ${err}`);
            process.exit(1);
        }
        // parse streaming response
        let fullText = "";
        const toolCalls = new Map();
        let firstChunk = true;
        const body = res.body;
        const reader = body.getReader();
        const decoder = new TextDecoder();
        let buffer = "";
        while (true) {
            const { done, value } = await reader.read();
            if (done)
                break;
            buffer += decoder.decode(value, { stream: true });
            const lines = buffer.split("\n");
            buffer = lines.pop() ?? "";
            for (const line of lines) {
                if (!line.startsWith("data: "))
                    continue;
                const data = line.slice(6).trim();
                if (data === "[DONE]")
                    continue;
                let chunk;
                try {
                    chunk = JSON.parse(data);
                }
                catch {
                    continue;
                }
                const choices = chunk.choices;
                if (!choices?.length)
                    continue;
                const delta = choices[0].delta;
                if (!delta)
                    continue;
                // stream text tokens
                if (delta.content && typeof delta.content === "string") {
                    if (firstChunk) {
                        (0, render_js_1.stopSpinner)();
                        console.log();
                        firstChunk = false;
                    }
                    (0, render_js_1.printToken)(delta.content);
                    fullText += delta.content;
                }
                // accumulate tool calls
                if (delta.tool_calls) {
                    const deltaToolCalls = delta.tool_calls;
                    for (const tc of deltaToolCalls) {
                        const index = tc.index;
                        if (!toolCalls.has(index)) {
                            toolCalls.set(index, { id: "", name: "", arguments: "" });
                        }
                        const existing = toolCalls.get(index);
                        if (tc.id)
                            existing.id = tc.id;
                        const fn = tc.function;
                        if (fn?.name)
                            existing.name = fn.name;
                        if (fn?.arguments)
                            existing.arguments += fn.arguments;
                    }
                }
            }
        }
        (0, render_js_1.stopSpinner)();
        // if no tool calls, we're done
        if (toolCalls.size === 0) {
            if (fullText) {
                console.log();
                // save assistant message
                messages.push({ role: "assistant", content: fullText });
                session.messages = messages;
                (0, settings_js_1.saveSession)(sessionPid, session);
            }
            break;
        }
        // build tool_calls array for assistant message
        const toolCallsArray = Array.from(toolCalls.values()).map((tc) => ({
            id: tc.id || `call_${Date.now()}`,
            type: "function",
            function: { name: tc.name, arguments: tc.arguments },
        }));
        messages.push({
            role: "assistant",
            content: fullText || "",
            tool_calls: toolCallsArray,
        });
        // execute each tool call
        for (const tc of toolCallsArray) {
            const tool = (0, registry_js_1.getTool)(tc.function.name);
            if (!tool) {
                messages.push({
                    role: "tool",
                    content: `Error: unknown tool ${tc.function.name}`,
                    tool_call_id: tc.id,
                    name: tc.function.name,
                });
                continue;
            }
            let params = {};
            try {
                params = JSON.parse(tc.function.arguments);
            }
            catch {
                params = {};
            }
            // determine display string for approval
            const displayArg = tc.function.name === "run_command"
                ? `$ ${params.command}`
                : tc.function.name === "fetch_url"
                    ? String(params.url)
                    : tc.function.name === "write_file"
                        ? String(params.path)
                        : String(Object.values(params)[0] ?? "");
            const needsApproval = (0, policy_js_1.requiresApproval)(tc.function.name, tool.requiresApproval, policy, tc.function.name === "run_command" ? String(params.command) : undefined);
            if (!needsApproval) {
                // silent tool call (e.g. read_file)
                (0, render_js_1.printToolCall)(tc.function.name, displayArg);
                const result = await tool.execute(params, { cwd });
                if (result.success)
                    (0, render_js_1.printToolSuccess)();
                else
                    (0, render_js_1.printToolError)(result.output);
                messages.push({
                    role: "tool",
                    content: result.output,
                    tool_call_id: tc.id,
                    name: tc.function.name,
                });
                continue;
            }
            // approval required
            const answer = await (0, render_js_1.promptApproval)(tc.function.name, displayArg);
            if (answer === "explain") {
                // ask the model to explain before re-prompting
                (0, render_js_1.printInfo)("\nChiedo a gianni di spiegarsi...\n");
                messages.push({
                    role: "tool",
                    content: "The user wants you to explain why you want to run this before they decide. Please explain your reasoning clearly.",
                    tool_call_id: tc.id,
                    name: tc.function.name,
                });
                // break inner loop, re-enter outer loop to get explanation
                (0, render_js_1.startSpinner)();
                break;
            }
            if (answer === "no") {
                (0, render_js_1.printInfo)("Rifiutato.\n");
                messages.push({
                    role: "tool",
                    content: "The user declined this action. Adjust your approach accordingly.",
                    tool_call_id: tc.id,
                    name: tc.function.name,
                });
                continue;
            }
            // execute
            const result = await tool.execute(params, { cwd });
            (0, render_js_1.printToolCall)(tc.function.name, displayArg);
            if (result.success)
                (0, render_js_1.printToolSuccess)();
            else
                (0, render_js_1.printToolError)(result.output);
            messages.push({
                role: "tool",
                content: result.output,
                tool_call_id: tc.id,
                name: tc.function.name,
            });
        }
        (0, render_js_1.startSpinner)();
    }
    (0, render_js_1.stopSpinner)();
}
