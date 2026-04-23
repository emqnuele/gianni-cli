export interface GianniConfig {
    apiKey?: string;
    model: string;
    permissions: {
        mode: "ask" | "auto" | "deny";
        allowlist: string[];
        denylist: string[];
    };
}
export declare const SUGGESTED_MODELS: {
    id: string;
    label: string;
}[];
export declare function loadConfig(): GianniConfig;
export declare function saveConfig(config: GianniConfig): void;
export declare function setConfigValue(key: string, value: string): void;
export interface Message {
    role: "user" | "assistant" | "tool";
    content: string | ToolResultContent[];
    tool_calls?: ToolCall[];
    tool_call_id?: string;
    name?: string;
}
export interface ToolCall {
    id: string;
    type: "function";
    function: {
        name: string;
        arguments: string;
    };
}
export interface ToolResultContent {
    type: "tool_result";
    tool_use_id: string;
    content: string;
}
export interface Session {
    messages: Message[];
    updatedAt: number;
}
export declare function loadSession(pid: string): Session;
export declare function saveSession(pid: string, session: Session): void;
