import { Button } from "@gremlet/ui/components/button";
import { Card, CardContent } from "@gremlet/ui/components/card";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { Link } from "@tanstack/react-router";
import { type FormEvent, useId, useState } from "react";
import type { Team } from "../queries";
import { controlClass, Field } from "../teams/fields";
import { type TemplateDetail, useTemplateActions, useTemplates } from "./template-api";
import { reason } from "./template-parts";

const slugOf = (name: string) =>
  name
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, "-")
    .replace(/^-+|-+$/g, "")
    .slice(0, 60);

// Save a team as a new template of the organization, or as the next version of one it already
// has. The platform says what is saved; avatars, the worker, members and memory are not.
export function SaveTeamAsTemplate({ team }: { team: Team }) {
  const { t } = useLingui();
  const id = useId();
  const actions = useTemplateActions();
  const own = (useTemplates().data ?? []).filter(
    (entry) => entry.source !== "builtin" && !entry.archived_at,
  );
  const [target, setTarget] = useState("new");
  const [slug, setSlug] = useState(slugOf(team.name));
  const [name, setName] = useState(team.name);
  const [note, setNote] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const [saved, setSaved] = useState<TemplateDetail>();
  const existing = own.find((entry) => entry.slug === target);
  const taken = target === "new" && own.some((entry) => entry.slug === slug.trim());

  async function save(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    setPending(true);
    setError("");
    try {
      setSaved(
        await actions.saveTeam({
          team_id: team.id,
          template: existing ? existing.slug : slug.trim(),
          ...(!existing && name.trim() && { name: name.trim() }),
          ...(note.trim() && { note: note.trim() }),
        }),
      );
    } catch (refusal) {
      setError(reason(refusal) || t`Could not save the template. Try again.`);
    } finally {
      setPending(false);
    }
  }

  return (
    <Card>
      <CardContent className="grid gap-3" data-save-as-template>
        <h3 className="font-medium">
          <Trans>Save as a template</Trans>
        </h3>
        <p className="text-sm text-muted-foreground">
          <Trans>
            Saves the team's setup, its lead and roster, and the rules it owns, so the same team can
            be hired again. Its worker, members, avatars and memory are not saved.
          </Trans>
        </p>
        {saved ? (
          <p role="status" className="text-sm">
            <Trans>
              Saved as {saved.name}, version {saved.current_version}.
            </Trans>{" "}
            <Link
              to="/settings/templates"
              search={{ template: saved.slug }}
              className="text-primary underline underline-offset-4"
            >
              <Trans>Open the template</Trans>
            </Link>
          </p>
        ) : (
          <form onSubmit={(event) => void save(event)} className="grid gap-3 sm:max-w-md">
            <Field id={`${id}-target`} label={<Trans>Save as</Trans>}>
              <select
                id={`${id}-target`}
                value={target}
                onChange={(event) => setTarget(event.target.value)}
                className={controlClass}
              >
                <option value="new">{t`A new template`}</option>
                {own.map((entry) => (
                  <option key={entry.slug} value={entry.slug}>
                    {t`The next version of ${entry.name}`}
                  </option>
                ))}
              </select>
            </Field>
            {!existing && (
              <>
                <Field id={`${id}-name`} label={<Trans>Template name</Trans>}>
                  <Input
                    id={`${id}-name`}
                    value={name}
                    maxLength={200}
                    onChange={(event) => setName(event.target.value)}
                  />
                </Field>
                <Field
                  id={`${id}-slug`}
                  label={<Trans>Short name</Trans>}
                  hint={
                    <Trans>
                      Lowercase letters, digits and hyphens. It names the template in files.
                    </Trans>
                  }
                >
                  <Input
                    id={`${id}-slug`}
                    value={slug}
                    maxLength={60}
                    pattern="[a-z0-9]+(-[a-z0-9]+)*"
                    required
                    onChange={(event) => setSlug(event.target.value)}
                    aria-describedby={`${id}-slug-hint`}
                  />
                </Field>
              </>
            )}
            <Field id={`${id}-note`} label={<Trans>What changed</Trans>}>
              <Input
                id={`${id}-note`}
                value={note}
                maxLength={2000}
                onChange={(event) => setNote(event.target.value)}
              />
            </Field>
            {taken && (
              <p role="alert" className="text-sm text-destructive">
                <Trans>
                  A template already has this short name. Choose it above to add a version.
                </Trans>
              </p>
            )}
            {error && (
              <p role="alert" className="text-sm text-destructive">
                {error}
              </p>
            )}
            <Button type="submit" className="w-fit" disabled={pending || taken}>
              {pending
                ? t`Saving…`
                : existing
                  ? t`Save version ${existing.current_version + 1}`
                  : t`Save the template`}
            </Button>
          </form>
        )}
      </CardContent>
    </Card>
  );
}
