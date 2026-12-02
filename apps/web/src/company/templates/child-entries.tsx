import { Button } from "@gremlet/ui/components/button";
import { Input } from "@gremlet/ui/components/input";
import { Trans, useLingui } from "@lingui/react/macro";
import { useId, useState } from "react";
import { controlClass } from "../teams/fields";
import {
  type ChildProject,
  type TemplateChild,
  type TemplateDetail,
  useTemplateActions,
  useTemplates,
} from "./template-api";
import { reason } from "./template-parts";

const plain = ({ key, template, version, min_standing, max_total, project }: TemplateChild) => ({
  key,
  template,
  version,
  min_standing,
  max_total,
  project: project ?? "inherit",
});

// The teams under a template, one level deep: change a range, pin another version, remove one or
// add one. The changes collect until they are published as the template's next version; teams
// already hired keep theirs.
export function ChildEntries({ template }: { template: TemplateDetail }) {
  const { t } = useLingui();
  const id = useId();
  const actions = useTemplateActions();
  const templates = (useTemplates().data ?? []).filter(
    (entry) => !entry.archived_at && entry.slug !== template.slug,
  );
  const saved = template.version.children.map(plain);
  const [children, setChildren] = useState(saved);
  const [adding, setAdding] = useState("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const changes =
    children.filter((child) => {
      const before = saved.find((entry) => entry.key === child.key);
      return !before || JSON.stringify(before) !== JSON.stringify(child);
    }).length + saved.filter((entry) => !children.some((child) => child.key === entry.key)).length;
  const invalid = children.find(
    (child) => child.max_total < child.min_standing || child.max_total < 1,
  );
  const nameOf = (slug: string) => templates.find((entry) => entry.slug === slug)?.name ?? slug;
  const latest = (slug: string) =>
    template.version.children.find((entry) => entry.template === slug)?.latest_version ??
    templates.find((entry) => entry.slug === slug)?.current_version ??
    1;
  const change = (key: string, patch: Partial<ReturnType<typeof plain>>) =>
    setChildren((rows) => rows.map((row) => (row.key === key ? { ...row, ...patch } : row)));

  async function publish() {
    setPending(true);
    setError("");
    try {
      await actions.publish(template.slug, {
        node: template.version.node,
        ...(template.version.project && { project: template.version.project }),
        children,
      });
    } catch (refusal) {
      setError(reason(refusal) || t`Could not publish the new version. Try again.`);
    } finally {
      setPending(false);
    }
  }

  return (
    <div className="space-y-2" data-child-entries>
      <ul className="divide-y rounded-lg border text-sm">
        <li className="px-3 py-2 font-medium">{template.version.node.name}</li>
        {children.map((child) => (
          <li
            key={child.key}
            className="grid gap-2 py-2 ps-6 pe-3 sm:grid-cols-[1fr_auto_auto_auto_auto_auto] sm:items-end"
            data-child={child.key}
          >
            <span className="font-medium sm:self-center">{nameOf(child.template)}</span>
            <label className="grid gap-1 text-xs text-muted-foreground">
              <Trans>Version</Trans>
              <select
                value={child.version}
                onChange={(event) => change(child.key, { version: Number(event.target.value) })}
                className={controlClass}
              >
                {Array.from({ length: latest(child.template) }, (_, index) => index + 1).map(
                  (version) => (
                    <option key={version} value={version}>
                      {version}
                    </option>
                  ),
                )}
              </select>
            </label>
            <label
              htmlFor={`${id}-${child.key}-start`}
              className="grid gap-1 text-xs text-muted-foreground"
            >
              <Trans>At the start</Trans>
              <Input
                id={`${id}-${child.key}-start`}
                type="number"
                min={0}
                className="w-20"
                value={child.min_standing}
                onChange={(event) =>
                  change(child.key, { min_standing: Number(event.target.value) })
                }
              />
            </label>
            <label
              htmlFor={`${id}-${child.key}-max`}
              className="grid gap-1 text-xs text-muted-foreground"
            >
              <Trans>Up to</Trans>
              <Input
                id={`${id}-${child.key}-max`}
                type="number"
                min={1}
                className="w-20"
                value={child.max_total}
                onChange={(event) => change(child.key, { max_total: Number(event.target.value) })}
              />
            </label>
            <label className="grid gap-1 text-xs text-muted-foreground">
              <Trans>Project</Trans>
              <select
                value={child.project}
                onChange={(event) =>
                  change(child.key, { project: event.target.value as ChildProject })
                }
                className={controlClass}
              >
                <option value="inherit">{t`The parent's`}</option>
                <option value="own">{t`Its own`}</option>
              </select>
            </label>
            <Button
              variant="ghost"
              size="sm"
              onClick={() => setChildren((rows) => rows.filter((row) => row.key !== child.key))}
            >
              <Trans>Remove</Trans>
            </Button>
          </li>
        ))}
      </ul>
      <div className="flex flex-wrap items-end gap-2">
        <label htmlFor={`${id}-add`} className="sr-only">
          <Trans>Template to add under it</Trans>
        </label>
        <select
          id={`${id}-add`}
          value={adding}
          onChange={(event) => setAdding(event.target.value)}
          className={`${controlClass} w-auto`}
        >
          <option value="">{t`Choose a template`}</option>
          {templates.map((entry) => (
            <option key={entry.slug} value={entry.slug}>
              {entry.name}
            </option>
          ))}
        </select>
        <Button
          variant="outline"
          size="sm"
          disabled={!adding}
          onClick={() => {
            const chosen = templates.find((entry) => entry.slug === adding);
            if (!chosen) return;
            let key = chosen.slug;
            for (let n = 2; children.some((child) => child.key === key); n++)
              key = `${chosen.slug}-${n}`;
            setChildren((rows) => [
              ...rows,
              {
                key,
                template: chosen.slug,
                version: chosen.current_version,
                min_standing: 1,
                max_total: 1,
                project: "inherit",
              },
            ]);
            setAdding("");
          }}
        >
          <Trans>Add a team under it</Trans>
        </Button>
      </div>
      {invalid && (
        <p role="alert" className="text-sm text-destructive">
          <Trans>{nameOf(invalid.template)} cannot start with more teams than it may have.</Trans>
        </p>
      )}
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
      {changes > 0 && (
        <div
          className="flex flex-wrap items-center gap-2 rounded-lg bg-muted/60 px-3 py-2 text-sm"
          data-unpublished
        >
          <span className="flex-1">
            {changes === 1 ? t`1 change not published` : t`${changes} changes not published`}
          </span>
          <Button size="sm" disabled={pending || Boolean(invalid)} onClick={() => void publish()}>
            <Trans>Publish version {template.current_version + 1}</Trans>
          </Button>
          <Button variant="outline" size="sm" disabled={pending} onClick={() => setChildren(saved)}>
            <Trans>Discard</Trans>
          </Button>
        </div>
      )}
      <p className="text-xs text-muted-foreground">
        <Trans>
          Teams already hired keep the version they were hired from. Trees deeper than one level
          come from a template file for now.
        </Trans>
      </p>
    </div>
  );
}
