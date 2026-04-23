import fs from "fs";
import path from "path";
import { registerTool, ToolContext, ToolResult } from "./registry.js";

registerTool({
  name: "read_file",
  description:
    "Read the contents of a file or list the contents of a directory. Use this to inspect files in the user's project.",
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
  async execute(params: Record<string, unknown>, ctx: ToolContext): Promise<ToolResult> {
    const target = path.resolve(ctx.cwd, params.path as string);
    try {
      const stat = fs.statSync(target);
      if (stat.isDirectory()) {
        const entries = fs.readdirSync(target, { withFileTypes: true });
        const output = entries
          .map((e) => `${e.isDirectory() ? "📁" : "📄"} ${e.name}`)
          .join("\n");
        return { success: true, output };
      }
      const content = fs.readFileSync(target, "utf-8");
      return { success: true, output: content };
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      return { success: false, output: `Error: ${msg}` };
    }
  },
});
