// Turkish is the source language: the Turkish text itself is the lookup key, so
// a missing translation falls back to readable Turkish instead of a key name.
//
//   Components:  {$t("Dosya seç")}   {$t("{n} sayfa", { n })}
//   Plain .ts:   tr("Kaydedildi: {name}", { name })
//   Constants:   msg("Birleştir") marks a text that is translated later with $t(...)
//   Errors:      $t / tr also understand texts produced by the Rust core.
//   Same Turkish word, two meanings: $t("Görsel##layer"); the part from ## on is never shown.
//
// `npm run check:i18n` fails when a used text has no English translation.
import { derived, get, writable } from "svelte/store";
import { en, enPatterns } from "./en";

export type Locale = "tr" | "en";
export type Params = Record<string, string | number>;
/** Plural texts pick their form from the `n` parameter. */
export type Translation = string | { one: string; other: string };

const STORAGE_KEY = "pdfkit-locale";

function initialLocale(): Locale {
  const saved = localStorage.getItem(STORAGE_KEY);
  if (saved === "tr" || saved === "en") return saved;
  return navigator.language.toLowerCase().startsWith("tr") ? "tr" : "en";
}

const store = writable<Locale>(initialLocale());
store.subscribe((value) => (document.documentElement.lang = value));

export const locale = {
  subscribe: store.subscribe,
  set(value: Locale) {
    localStorage.setItem(STORAGE_KEY, value);
    store.set(value);
  },
};

function fill(text: string, params?: Params): string {
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name) => (name in params ? String(params[name]) : whole));
}

const withoutContext = (text: string): string => text.replace(/##\w+$/, "");

function translate(current: Locale, text: string, params?: Params): string {
  if (current === "tr") return fill(withoutContext(text), params);
  const entry = en[text];
  if (typeof entry === "string") return fill(entry, params);
  if (entry) return fill(Number(params?.n) === 1 ? entry.one : entry.other, params);
  // An error about one of several files; the reason is a text of its own.
  const inFile = text.match(/^("[^"\n]+": )(.+)$/s);
  if (inFile) return inFile[1] + translate(current, inFile[2]);
  for (const [pattern, replacement] of enPatterns) {
    if (pattern.test(text)) return text.replace(pattern, replacement);
  }
  return fill(withoutContext(text), params);
}

/** Reactive translator for components. */
export const t = derived(store, (current) => (text: string, params?: Params) => translate(current, text, params));

/** Translator for code outside components; reads the language at call time. */
export const tr = (text: string, params?: Params): string => translate(get(store), text, params);

/** Marks a text for translation without translating it yet. */
export const msg = <T extends string>(text: T): T => text;

/** pdf.js reports these in English; the names are its error classes. */
const pdfJsErrors: Record<string, string> = {
  PasswordException: msg("Belge parola korumalı."),
  InvalidPDFException: msg("Dosya bozuk veya geçerli bir PDF değil."),
};

/** Turns anything thrown (including errors of pdf.js and the Rust core) into display text. */
export const errorText = (error: unknown): string =>
  error instanceof Error ? tr(pdfJsErrors[error.name] ?? error.message) : tr(String(error ?? ""));

/** BCP 47 tag for dates, numbers and case conversion. */
export const localeTag = (current: Locale = get(store)): string => (current === "tr" ? "tr-TR" : "en-GB");
