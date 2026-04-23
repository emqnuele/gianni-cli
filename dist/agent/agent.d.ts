import { GianniConfig } from "../config/settings.js";
import "../tools/read-file.js";
import "../tools/write-file.js";
import "../tools/run-command.js";
import "../tools/fetch-url.js";
export declare function runAgent(prompt: string, config: GianniConfig): Promise<void>;
