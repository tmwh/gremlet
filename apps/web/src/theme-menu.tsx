import { Button } from "@gremlet/ui/components/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@gremlet/ui/components/dropdown-menu";
import { useTheme } from "@gremlet/ui/gremlet/theme-provider";
import { msg } from "@lingui/core/macro";
import { useLingui } from "@lingui/react/macro";
import { ChevronDown, Monitor, Moon, Sun } from "lucide-react";

const choices = [
  { value: "system", icon: Monitor, label: msg`System` },
  { value: "light", icon: Sun, label: msg`Light` },
  { value: "dark", icon: Moon, label: msg`Dark` },
] as const;

export function ThemeMenu() {
  const { i18n, t } = useLingui();
  const { preference, setPreference } = useTheme();
  const choice = choices.find(({ value }) => value === preference) ?? choices[0];
  return (
    <DropdownMenu>
      <DropdownMenuTrigger render={<Button variant="outline" size="sm" />}>
        <choice.icon aria-hidden />
        <span>{t`Theme`}</span>
        <ChevronDown className="size-3 text-muted-foreground" aria-hidden />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="min-w-36" aria-label={t`Appearance`}>
        <DropdownMenuRadioGroup
          value={preference}
          onValueChange={(next) => {
            const selected = choices.find(({ value }) => value === next);
            if (selected) setPreference(selected.value);
          }}
        >
          {choices.map(({ value, icon: Icon, label }) => (
            <DropdownMenuRadioItem key={value} value={value} closeOnClick>
              <Icon aria-hidden />
              {i18n._(label)}
            </DropdownMenuRadioItem>
          ))}
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
