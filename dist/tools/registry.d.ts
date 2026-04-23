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
export declare function registerTool(tool: Tool): void;
export declare function getTool(name: string): Tool | undefined;
export declare function getAllTools(): Tool[];
export declare function getToolDefinitions(): {
    type: "function";
    function: {
        name: string;
        description: string;
        parameters: object;
    };
}[];
