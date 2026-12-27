// Checks that every text passed to $t / t / tr / msg has an English translation
// and that no Turkish text is left outside those calls.
//   node scripts/check-i18n.mjs [path-prefix ...]   limits the report to some files
import { readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, join, relative } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const { en, enPatterns } = await import("../src/lib/i18n/en/index.ts");
const only = process.argv.slice(2).map((p) => p.replaceAll("\\", "/"));

const walk = (dir) =>
  readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return name === "i18n" ? [] : walk(path);
    return /\.(svelte|ts)$/.test(name) ? [path] : [];
  });

const LITERAL = String.raw`"(?:[^"\\\n]|\\.)*"|'(?:[^'\\\n]|\\.)*'|` + "`(?:[^`\\\\]|\\\\.)*`";
const CALL = new RegExp(String.raw`(?<![\w.])(?:\$t|t|tr|msg)\(\s*(${LITERAL})`, "g");
const TURKISH = /[çğıöşüÇĞİÖŞÜ]/;
const problems = [];
const used = new Set();
const slots = (text) => [...new Set(text.match(/\{\w+\}/g) ?? [])].sort().join();

for (const file of walk(join(root, "src"))) {
  const name = relative(root, file).replaceAll("\\", "/");
  const source = readFileSync(file, "utf8").replaceAll("\r\n", "\n");
  const report = only.length === 0 || only.some((p) => name.startsWith(p));
  const lineOf = (index) => source.slice(0, index).split("\n").length;
  const blank = (text) => text.replace(/[^\n]/g, " ");

  let rest = source.replace(CALL, (whole, literal, index) => {
    if (literal.startsWith("`") && literal.includes("${")) {
      if (report) problems.push(`${name}:${lineOf(index)}  use {placeholders} instead of \${...} in ${literal}`);
      return blank(whole);
    }
    const key = new Function(`return ${literal}`)();
    used.add(key);
    if (report && !(key in en) && !enPatterns.some(([p]) => p.test(key)))
      problems.push(`${name}:${lineOf(index)}  no translation: ${JSON.stringify(key)}`);
    return blank(whole);
  });
  if (!report) continue;
  rest = rest
    .replace(/<!--[\s\S]*?-->/g, blank)
    .replace(/\/\*[\s\S]*?\*\//g, blank)
    .replace(/(^|[^:"'`])\/\/.*$/gm, (m, before) => before + blank(m.slice(before.length)));
  rest.split("\n").forEach((line, i) => {
    if (TURKISH.test(line) && !source.split("\n")[i].includes("i18n-ignore"))
      problems.push(`${name}:${i + 1}  untranslated: ${line.trim().slice(0, 110)}`);
  });
}

for (const [key, value] of Object.entries(en)) {
  for (const text of typeof value === "string" ? [value] : [value.one, value.other])
    if (slots(key) !== slots(text) && !(typeof value === "object" && slots(text + "{n}") === slots(key)))
      problems.push(`placeholders differ: ${JSON.stringify(key)} -> ${JSON.stringify(text)}`);
}

console.log(problems.join("\n"));
console.log(`\n${used.size} texts used, ${Object.keys(en).length} translated, ${problems.length} problem(s)`);
process.exit(problems.length ? 1 : 0);
