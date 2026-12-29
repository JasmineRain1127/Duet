import { useEffect, useLayoutEffect, useState } from "react";
import { emit, listen } from "@tauri-apps/api/event";
import { Effect, EffectState, getCurrentWindow } from "@tauri-apps/api/window";
import { isTauriRuntime, setTrayPopoverTheme } from "./api";

export type ThemeMode = "system" | "light" | "dark";
export type Appearance = Exclude<ThemeMode, "system">;

export const THEME_LABELS: Record<ThemeMode, string> = {
  system: "跟随系统",
  light: "浅色玻璃",
  dark: "深色玻璃",
};

const THEME_KEY = "duet.theme";
const THEME_EVENT = "duet://theme-changed";
const DARK_QUERY = "(prefers-color-scheme: dark)";

function parseThemeMode(raw: string | null): ThemeMode {
  if (raw === "light" || raw === "dark" || raw === "system") return raw;
  return "system";
}

function readTheme(): ThemeMode {
  try {
    const stored = localStorage.getItem(THEME_KEY);
    if (stored === "light" || stored === "dark") return stored;
  } catch {
    // The window can still switch themes if storage is unavailable.
  }
  return "system";
}

let nativeUpdate = Promise.resolve();

function syncWindowAppearance(mode: ThemeMode, macGlass: boolean) {
  // Keep native theme and material changes in order during rapid toggles.
  nativeUpdate = nativeUpdate.then(async () => {
    const window = getCurrentWindow();
    if (window.label === "tray-popover") {
      await setTrayPopoverTheme(mode);
      return;
    }
    await window.setTheme(mode === "system" ? null : mode);
    if (macGlass) {
      await window.setEffects({
        effects: [Effect.Popover],
        state: EffectState.FollowsWindowActiveState,
        radius: 14,
      });
    }
  }).catch((error) => console.warn("Duet native appearance could not be updated", error));
}

export function useTheme(macGlass: boolean) {
  const [mode, setMode] = useState<ThemeMode>(readTheme);
  const [systemDark, setSystemDark] = useState(() => window.matchMedia(DARK_QUERY).matches);
  const appearance: Appearance = mode === "system" ? (systemDark ? "dark" : "light") : mode;

  useEffect(() => {
    const query = window.matchMedia(DARK_QUERY);
    const update = () => setSystemDark(query.matches);
    query.addEventListener("change", update);
    update();
    return () => query.removeEventListener("change", update);
  }, []);

  useLayoutEffect(() => {
    const root = document.documentElement;
    root.classList.toggle("dark", appearance === "dark");
    root.classList.toggle("light", appearance === "light");
  }, [appearance]);

  useEffect(() => {
    if (isTauriRuntime()) syncWindowAppearance(mode, macGlass);
  }, [mode, macGlass]);

  useEffect(() => {
    const onStorage = (event: StorageEvent) => {
      if (event.key === THEME_KEY) {
        setMode(parseThemeMode(event.newValue));
      }
    };
    window.addEventListener("storage", onStorage);

    let active = true;
    let unlisten: (() => void) | undefined;
    if (isTauriRuntime()) {
      listen<ThemeMode>(THEME_EVENT, ({ payload }) => {
        setMode(parseThemeMode(payload));
      })
        .then((fn) => {
          if (active) unlisten = fn;
          else fn();
        })
        .catch(() => {});
    }

    return () => {
      active = false;
      window.removeEventListener("storage", onStorage);
      unlisten?.();
    };
  }, []);

  const selectTheme = (next: ThemeMode) => {
    setMode(next);
    try {
      localStorage.setItem(THEME_KEY, next);
    } catch {
      // The selected appearance remains active for this session.
    }
    if (isTauriRuntime()) {
      emit(THEME_EVENT, next).catch(() => {});
    }
  };

  return { mode, appearance, selectTheme };
}
