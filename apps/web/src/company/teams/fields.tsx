import { Label } from "@gremlet/ui/components/label";
import { msg } from "@lingui/core/macro";
import type { ReactNode } from "react";

export const harnessLabels = {
  claude_code: msg`Claude Code`,
  codex: msg`Codex CLI`,
  oh_my_pi: msg`oh-my-pi`,
};

export const accessLabels = {
  write: msg`Write`,
  read: msg`Read only`,
  none: msg`No checkout`,
};

export const accessRank = { none: 0, read: 1, write: 2 };
export const accessOptions = ["write", "read", "none"] as const;

export const controlClass =
  "w-full min-w-0 rounded-lg border border-input bg-background px-2.5 py-1.5 text-base outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 disabled:opacity-50 md:text-sm";

export const listItems = (value: string) => [
  ...new Set(
    value
      .split(/[,\n]/)
      .map((item) => item.trim())
      .filter(Boolean),
  ),
];

export function Field({
  id,
  label,
  hint,
  children,
}: {
  id: string;
  label: ReactNode;
  hint?: ReactNode;
  children: ReactNode;
}) {
  return (
    <div className="grid min-w-0 gap-2">
      <Label htmlFor={id}>{label}</Label>
      {children}
      {hint && (
        <p id={`${id}-hint`} className="text-xs leading-5 text-muted-foreground">
          {hint}
        </p>
      )}
    </div>
  );
}
