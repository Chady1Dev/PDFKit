import type { Translation } from "../index";
import { backend, backendPatterns } from "./backend.ts";
import { common } from "./common.ts";
import { compare, comparePatterns } from "./compare.ts";
import { documents } from "./documents.ts";
import { editor } from "./editor.ts";
import { tools } from "./tools.ts";

export const en: Record<string, Translation> = { ...backend, ...common, ...compare, ...documents, ...editor, ...tools };

/** For texts assembled in Rust, where the variable parts are already filled in. */
export const enPatterns: [RegExp, string][] = [...backendPatterns, ...comparePatterns];
