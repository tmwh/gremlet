import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { useLingui } from "@lingui/react/macro";
import { useState } from "react";
import { getInstanceUrl } from "../instance-config";
import { desktop } from "./api";

export function InstanceForm({
  submitLabel,
  onSaved,
}: {
  submitLabel: string;
  onSaved?: (origin: string) => void;
}) {
  const { t } = useLingui();
  const [value, setValue] = useState(() => getInstanceUrl()?.origin ?? "");
  const [error, setError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);

  return (
    <form
      className="space-y-4"
      onSubmit={async (event) => {
        event.preventDefault();
        setSaving(true);
        setError(null);
        try {
          onSaved?.(await desktop.saveInstanceUrl(value));
        } catch (reason) {
          setError(String(reason));
        } finally {
          setSaving(false);
        }
      }}
    >
      <div className="space-y-2">
        <Label htmlFor="instance-url">{t`Instance address`}</Label>
        <Input
          id="instance-url"
          type="url"
          required
          autoFocus
          autoComplete="off"
          spellCheck={false}
          placeholder="https://gremlet.example.com"
          value={value}
          aria-invalid={error !== null}
          aria-describedby={error ? "instance-url-error" : undefined}
          onChange={(event) => setValue(event.target.value)}
        />
        {error ? (
          <p id="instance-url-error" role="alert" className="text-sm text-destructive">
            {error}
          </p>
        ) : null}
      </div>
      <Button type="submit" disabled={saving}>
        {submitLabel}
      </Button>
    </form>
  );
}
