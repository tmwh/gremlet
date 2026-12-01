import {
  defaultTheme,
  isThemeId,
  type ResolvedTheme,
  type ThemeId,
  themeTokens,
} from "@gremlet/tokens";
import { darkPreferenceQuery, themeIdStorageKey, themeStorageKey } from "@gremlet/ui/lib/theme";
import {
  createContext,
  type ReactNode,
  useContext,
  useEffect,
  useLayoutEffect,
  useState,
} from "react";

export type ThemePreference = ResolvedTheme | "system";

type ThemeContextValue = {
  preference: ThemePreference;
  resolvedTheme: ResolvedTheme;
  setPreference: (preference: ThemePreference) => void;
  themeId: ThemeId;
  setThemeId: (theme: ThemeId) => void;
};

const ThemeContext = createContext<ThemeContextValue | null>(null);

function readPreference(key: string) {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function savePreference(key: string, value: string) {
  try {
    localStorage.setItem(key, value);
  } catch {
    return;
  }
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [preference, setPreference] = useState<ThemePreference>(() => {
    const value = readPreference(themeStorageKey);
    return value === "light" || value === "dark" ? value : "system";
  });
  const [themeId, setThemeId] = useState<ThemeId>(() => {
    const value = readPreference(themeIdStorageKey);
    return isThemeId(value) ? value : defaultTheme;
  });
  const [systemDark, setSystemDark] = useState(() => matchMedia(darkPreferenceQuery).matches);
  const resolvedTheme = preference === "system" ? (systemDark ? "dark" : "light") : preference;

  useEffect(() => {
    const media = matchMedia(darkPreferenceQuery);
    const sync = () => setSystemDark(media.matches);
    media.addEventListener("change", sync);
    sync();
    return () => media.removeEventListener("change", sync);
  }, []);

  useLayoutEffect(() => {
    const root = document.documentElement;
    root.dataset.theme = themeId;
    root.classList.toggle("dark", resolvedTheme === "dark");
    root.classList.toggle("light", resolvedTheme === "light");
    root.style.removeProperty("background-color");
    document
      .querySelector('meta[name="theme-color"]')
      ?.setAttribute("content", themeTokens(resolvedTheme, themeId).background);
  }, [resolvedTheme, themeId]);

  function chooseMode(next: ThemePreference) {
    setPreference(next);
    savePreference(themeStorageKey, next);
  }

  function chooseTheme(next: ThemeId) {
    setThemeId(next);
    savePreference(themeIdStorageKey, next);
  }

  return (
    <ThemeContext.Provider
      value={{
        preference,
        resolvedTheme,
        setPreference: chooseMode,
        themeId,
        setThemeId: chooseTheme,
      }}
    >
      {children}
    </ThemeContext.Provider>
  );
}

export function useTheme() {
  const theme = useContext(ThemeContext);
  if (!theme) throw new Error("useTheme must be used within ThemeProvider.");
  return theme;
}
