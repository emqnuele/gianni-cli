import { GianniConfig } from "../config/settings.js";
export interface Policy {
    mode: "ask" | "auto" | "deny";
    allowlist: string[];
    denylist: string[];
}
export declare function setSessionPolicy(override: Partial<Policy>): void;
export declare function getPolicy(config: GianniConfig): Policy;
export declare function isAllowlisted(command: string, policy: Policy): boolean;
export declare function isDenylisted(command: string, policy: Policy): boolean;
export declare function requiresApproval(toolName: string, toolDefault: boolean, policy: Policy, command?: string): boolean;
