import { GianniConfig } from "../config/settings.js";

export interface Policy {
  mode: "ask" | "auto" | "deny";
  allowlist: string[];
  denylist: string[];
}

// in-memory session override — lives only for the process lifetime
let sessionOverride: Partial<Policy> | null = null;

export function setSessionPolicy(override: Partial<Policy>) {
  sessionOverride = override;
}

export function getPolicy(config: GianniConfig): Policy {
  const base: Policy = {
    mode: config.permissions.mode,
    allowlist: config.permissions.allowlist,
    denylist: config.permissions.denylist,
  };
  if (!sessionOverride) return base;
  return { ...base, ...sessionOverride };
}

export function isAllowlisted(command: string, policy: Policy): boolean {
  return policy.allowlist.some((entry) =>
    command.trim().startsWith(entry)
  );
}

export function isDenylisted(command: string, policy: Policy): boolean {
  return policy.denylist.some((entry) =>
    command.trim().includes(entry)
  );
}

export function requiresApproval(
  toolName: string,
  toolDefault: boolean,
  policy: Policy,
  command?: string
): boolean {
  if (policy.mode === "auto") return false;
  if (policy.mode === "deny") return true;
  // ask mode
  if (toolName === "run_command" && command) {
    if (isDenylisted(command, policy)) return true;
    if (isAllowlisted(command, policy)) return false;
  }
  return toolDefault;
}
