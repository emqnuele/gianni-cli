"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
exports.registerTool = registerTool;
exports.getTool = getTool;
exports.getAllTools = getAllTools;
exports.getToolDefinitions = getToolDefinitions;
const tools = new Map();
function registerTool(tool) {
    tools.set(tool.name, tool);
}
function getTool(name) {
    return tools.get(name);
}
function getAllTools() {
    return Array.from(tools.values());
}
function getToolDefinitions() {
    return getAllTools().map((t) => ({
        type: "function",
        function: {
            name: t.name,
            description: t.description,
            parameters: t.parameters,
        },
    }));
}
