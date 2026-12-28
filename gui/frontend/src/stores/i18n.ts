// Reactive zero-dependency EN/RU localization store for SolidJS 1.9.
import { createSignal } from "solid-js";
import type { LanguageMode } from "../ipc/types";

export type ActiveLocale = "en" | "ru";

const LANG_STORAGE_KEY = "rsrar.language";

function detectSystemLocale(): ActiveLocale {
  if (typeof navigator !== "undefined") {
    const lang = (navigator.language || navigator.languages?.[0] || "en").toLowerCase();
    if (lang.startsWith("ru")) return "ru";
  }
  return "en";
}

function readInitialMode(): LanguageMode {
  if (typeof window !== "undefined") {
    const q = new URLSearchParams(window.location.search).get("lang");
    if (q === "en" || q === "ru" || q === "auto") return q;
    try {
      const saved = localStorage.getItem(LANG_STORAGE_KEY);
      if (saved === "en" || saved === "ru" || saved === "auto") return saved;
    } catch {
      // Ignore storage restrictions.
    }
  }
  return "auto";
}

export function resolveLocale(mode: LanguageMode): ActiveLocale {
  if (mode === "en" || mode === "ru") return mode;
  return detectSystemLocale();
}

const initialMode = readInitialMode();
const [languageMode, setLanguageModeSignal] = createSignal<LanguageMode>(initialMode);
const [locale, setLocaleSignal] = createSignal<ActiveLocale>(resolveLocale(initialMode));

if (typeof document !== "undefined") {
  document.documentElement.lang = locale();
}

export { languageMode, locale };

export function applyLanguageMode(mode: LanguageMode, explicit = false): void {
  if (explicit && typeof window !== "undefined") {
    try {
      const url = new URL(window.location.href);
      if (url.searchParams.has("lang")) {
        url.searchParams.delete("lang");
        window.history.replaceState(null, "", url.toString());
      }
    } catch {
      // Ignore history restrictions.
    }
  }
  const queryOverride =
    !explicit && typeof window !== "undefined"
      ? new URLSearchParams(window.location.search).get("lang")
      : null;
  const effectiveMode: LanguageMode =
    queryOverride === "en" || queryOverride === "ru" ? queryOverride : mode;
  const next = resolveLocale(effectiveMode);
  setLanguageModeSignal(mode);
  setLocaleSignal(next);
  if (typeof document !== "undefined") {
    document.documentElement.lang = next;
  }
  try {
    localStorage.setItem(LANG_STORAGE_KEY, mode);
  } catch {
    // Ignore storage quota errors.
  }
}

/** Reactive inline translation helper: reads `locale()` on every evaluation inside SolidJS JSX. */
export function tr(en: string, ru: string): string {
  return locale() === "ru" ? ru : en;
}
