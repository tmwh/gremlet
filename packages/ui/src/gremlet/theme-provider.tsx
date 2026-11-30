import { type ResolvedTheme, themeTokens } from "@gremlet/tokens";
import { darkPreferenceQuery, themeStorageKey } from "@gremlet/ui/lib/theme";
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
};

const ThemeContext = createContext<ThemeContextValue | null>(null);

function getPreference(): ThemePreference {
  try {
    const value = localStorage.getItem(themeStorageKey);
    return value === "light" || value === "dark" ? value : "system";
  } catch {
    return "system";
  }
}

export function ThemeProvider({ children }: { children: ReactNode }) {
  const [preference, setPreference] = useState(getPreference);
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
    document.documentElement.classList.toggle("dark", resolvedTheme === "dark");
    document.documentElement.classList.toggle("light", resolvedTheme === "light");
    document
      .querySelector('meta[name="theme-color"]')
      ?.setAttribute("content", themeTokens(resolvedTheme).background);
  }, [resolvedTheme]);

  function chooseTheme(next: ThemePreference) {
    setPreference(next);
    try {
      localStorage.setItem(themeStorageKey, next);
    } catch {
      return;
    }
  }

  return (
    <ThemeContext.Provider value={{ preference, resolvedTheme, setPreference: chooseTheme }}>
      {children}
    </ThemeContext.Provider>
  );
}

export function useTheme() {
  const theme = useContext(ThemeContext);
  if (!theme) throw new Error("useTheme must be used within ThemeProvider.");
  return theme;
}
