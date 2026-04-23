import fs from "fs";
import path from "path";
import { registerTool, ToolContext, ToolResult } from "./registry.js";

registerTool({
  name: "write_file",
  description:
    "Create a new file or overwrite an existing one with the given content. Parent directories are created automatically.",
  parameters: {
    type: "object",
    properties: {
      path: { type: "string", description: "File path (relative to cwd or absolute)" },
      content: { type: "string", description: "Content to write" },
    },
    required: ["path", "content"],
  },
  requiresApproval: true,
  async execute(params: Record<string, unknown>, ctx: ToolContext): Promise<ToolResult> {
    const target = path.resolve(ctx.cwd, params.path as string);
    try {
      fs.mkdirSync(path.dirname(target), { recursive: true });
      fs.writeFileSync(target, params.content as string, "utf-8");
      return { success: true, output: `Written: ${target}` };
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      return { success: false, output: `Error: ${msg}` };
    }
  },
});
