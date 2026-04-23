export interface ToolResult {
  success: boolean;
  output: string;
}

export interface ToolContext {
  cwd: string;
}

export interface Tool {
  name: string;
  description: string;
  parameters: object;
  requiresApproval: boolean;
  execute(params: Record<string, unknown>, ctx: ToolContext): Promise<ToolResult>;
}

const tools: Map<string, Tool> = new Map();

export function registerTool(tool: Tool) {
  tools.set(tool.name, tool);
}

export function getTool(name: string): Tool | undefined {
  return tools.get(name);
}

export function getAllTools(): Tool[] {
  return Array.from(tools.values());
}

export function getToolDefinitions() {
  return getAllTools().map((t) => ({
    type: "function" as const,
    function: {
      name: t.name,
      description: t.description,
      parameters: t.parameters,
    },
  }));
}
