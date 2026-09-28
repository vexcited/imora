// the colour theme: light, dark, or the system's, kept in the browser like gallery's theme manager.

import { createSignal } from "solid-js";

export type ThemePreference = "light" | "dark" | "system";

const KEY = "imora.theme";
const media = window.matchMedia("(prefers-color-scheme: dark)");

const read = (): ThemePreference => {
  try {
    const stored = localStorage.getItem(KEY);
    if (stored === "light" || stored === "dark" || stored === "system") return stored;
  } catch {}
  return "system";
};

const [preference, setPreference] = createSignal<ThemePreference>(read());
const [systemDark, setSystemDark] = createSignal(media.matches);

/** whether the page shows dark right now. */
export const isDark = () => preference() === "dark" || (preference() === "system" && systemDark());

export const themePreference = preference;

const apply = () => {
  const dark = isDark();
  document.documentElement.classList.toggle("dark", dark);
  document.documentElement.style.colorScheme = dark ? "dark" : "light";
};

media.addEventListener("change", (event) => {
  setSystemDark(event.matches);
  apply();
});

export function setThemePreference(next: ThemePreference) {
  try {
    localStorage.setItem(KEY, next);
  } catch {}
  setPreference(next);
  apply();
}

/** gallery's shift+t, between light and dark. */
export const toggleTheme = () => setThemePreference(isDark() ? "light" : "dark");

apply();
