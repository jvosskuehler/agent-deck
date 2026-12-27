// Auswahl-Listen des Einstellungsfensters und die Zuordnung Wert → Segment.
//
// Die Werte sind die, die Rust in SettingsView erwartet und schreibt; die Labels sind
// die Segment-Beschriftungen. Reihenfolgen wie in einstellungen-glas.html.

import type { Lang } from "./i18n";

export interface Option {
  value: string;
  label: string;
}

/** `""` = „Standard“: ohne `--model`, Claude Code wählt selbst. */
export function modelOptions(lang: Lang = "de"): Option[] {
  return [
    { value: "", label: lang === "en" ? "Default" : "Standard" },
    { value: "opus[1m]", label: "Opus" },
    { value: "fable", label: "Fable" },
    { value: "sonnet", label: "Sonnet" },
    { value: "haiku", label: "Haiku" },
  ];
}

export function modeOptions(lang: Lang): Option[] {
  return [
    { value: "default", label: lang === "en" ? "Default" : "Standard" },
    { value: "acceptEdits", label: "Edits" },
    { value: "plan", label: "Plan" },
    { value: "auto", label: "Auto" },
    { value: "bypassPermissions", label: "Bypass" },
  ];
}

/** Effort als Label wie in SettingsView (`Ultracode`, `max` …), aufsteigend sortiert. */
export function effortOptions(): Option[] {
  return [
    { value: "low", label: "low" },
    { value: "medium", label: "medium" },
    { value: "high", label: "high" },
    { value: "xhigh", label: "xhigh" },
    { value: "max", label: "max" },
    { value: "Ultracode", label: "ultra" },
  ];
}

export function languageOptions(): Option[] {
  // Jede Sprache in sich selbst benannt: wer die andere sucht, soll sie lesen können.
  return [
    { value: "german", label: "Deutsch" },
    { value: "english", label: "English" },
  ];
}

export function edgeOptions(lang: Lang): Option[] {
  const de = lang !== "en";
  return [
    { value: "top", label: de ? "Oben" : "Top" },
    { value: "left", label: de ? "Links" : "Left" },
    { value: "right", label: de ? "Rechts" : "Right" },
    { value: "bottom", label: de ? "Unten" : "Bottom" },
    { value: "off", label: de ? "Frei" : "Free" },
  ];
}

/** Automatisches `/compact` an oder aus. */
export function autoCompactOptions(lang: Lang): Option[] {
  const de = lang !== "en";
  return [
    { value: "on", label: de ? "An" : "On" },
    { value: "off", label: de ? "Aus" : "Off" },
  ];
}

/** Selbst-Update an oder aus. */
export function updateOptions(lang: Lang): Option[] {
  const de = lang !== "en";
  return [
    { value: "on", label: de ? "Automatisch" : "Automatic" },
    { value: "off", label: de ? "Aus" : "Off" },
  ];
}

/** Hell/Dunkel: wie Windows, fest hell, fest dunkel oder Windows nach dem Sonnenstand. */
export function appearanceOptions(lang: Lang): Option[] {
  const de = lang !== "en";
  return [
    { value: "system", label: "System" },
    { value: "light", label: de ? "Hell" : "Light" },
    { value: "dark", label: de ? "Dunkel" : "Dark" },
    { value: "sun", label: de ? "Sonne" : "Sun" },
  ];
}

/** Wo neue Agenten laufen: Windows (PowerShell) oder WSL. */
export function agentEnvOptions(): Option[] {
  return [
    { value: "windows", label: "Windows" },
    { value: "wsl", label: "WSL" },
  ];
}

/**
 * Welches Segment zeigt den Wert <value>? Leer trifft nur ein leeres Segment („Standard“). Erst exakt, dann ohne Groß/klein, dann über
 * den Kern (`opus` trifft `opus[1m]`): settings.json kann ältere oder gekürzte Werte
 * enthalten, und ein Fenster ohne markiertes Segment sähe kaputt aus. Kein Treffer → null.
 */
export function matchOption(options: readonly Option[], value: string): string | null {
  const v = value.trim();
  if (v === "") return options.some((o) => o.value === "") ? "" : null;
  const exact = options.find((o) => o.value === v);
  if (exact) return exact.value;
  const lower = v.toLowerCase();
  const folded = options.find((o) => o.value.toLowerCase() === lower);
  if (folded) return folded.value;
  const core = (s: string) => s.toLowerCase().replace(/\[.*\]$/, "");
  const byCore = options.find((o) => core(o.value) === core(v));
  return byCore ? byCore.value : null;
}
