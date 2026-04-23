"use strict";
Object.defineProperty(exports, "__esModule", { value: true });
exports.setSessionPolicy = setSessionPolicy;
exports.getPolicy = getPolicy;
exports.isAllowlisted = isAllowlisted;
exports.isDenylisted = isDenylisted;
exports.requiresApproval = requiresApproval;
// in-memory session override — lives only for the process lifetime
let sessionOverride = null;
function setSessionPolicy(override) {
    sessionOverride = override;
}
function getPolicy(config) {
    const base = {
        mode: config.permissions.mode,
        allowlist: config.permissions.allowlist,
        denylist: config.permissions.denylist,
    };
    if (!sessionOverride)
        return base;
    return { ...base, ...sessionOverride };
}
function isAllowlisted(command, policy) {
    return policy.allowlist.some((entry) => command.trim().startsWith(entry));
}
function isDenylisted(command, policy) {
    return policy.denylist.some((entry) => command.trim().includes(entry));
}
function requiresApproval(toolName, toolDefault, policy, command) {
    if (policy.mode === "auto")
        return false;
    if (policy.mode === "deny")
        return true;
    // ask mode
    if (toolName === "run_command" && command) {
        if (isDenylisted(command, policy))
            return true;
        if (isAllowlisted(command, policy))
            return false;
    }
    return toolDefault;
}
