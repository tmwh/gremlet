import { themes } from "@gremlet/tokens";
import { Dialog, DialogContent, DialogTitle } from "@gremlet/ui/components/dialog";
import { useTheme } from "@gremlet/ui/gremlet/theme-provider";
import { msg } from "@lingui/core/macro";
import { useLingui } from "@lingui/react/macro";
import { useNavigate } from "@tanstack/react-router";
import {
  ArrowLeft,
  CircleDot,
  Folder,
  type LucideIcon,
  Monitor,
  Moon,
  Palette,
  Plus,
  Search,
  Sun,
  Users,
} from "lucide-react";
import { type KeyboardEvent, useContext, useId, useRef, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { useProjects, useTeams } from "../company/queries";
import { getInstanceUrl } from "../instance-config";
import { surfaces } from "../surfaces";
import { type Issue, useIssue, useIssueList } from "../use-issue-list";

type Option = {
  id: string;
  label: string;
  detail?: string;
  icon: LucideIcon;
  select: () => void;
};

const destinations = [surfaces.issues, surfaces.projects, surfaces.teams] as const;
const modes = [
  { id: "system", label: msg`System`, icon: Monitor },
  { id: "light", label: msg`Light`, icon: Sun },
  { id: "dark", label: msg`Dark`, icon: Moon },
] as const;

export function CommandPalette({
  onClose,
  onNewIssue,
  onSelectIssue,
}: {
  onClose(): void;
  onNewIssue(text?: string): void;
  onSelectIssue(issue: Issue): void;
}) {
  const { i18n, t } = useLingui();
  const navigate = useNavigate();
  const theme = useTheme();
  const session = useContext(ApiSessionContext);
  const instance = getInstanceUrl();
  const projects = useProjects();
  const teams = useTeams();
  const recentIssues = useIssueList(instance, session);
  const [query, setQuery] = useState("");
  const [appearance, setAppearance] = useState(false);
  const [activeId, setActiveId] = useState<string>();
  const input = useRef<HTMLInputElement>(null);
  const results = useRef<HTMLDivElement>(null);
  const listId = useId();
  const text = query.trim();
  const needle = text.toLocaleLowerCase(i18n.locale);
  const reference =
    !appearance && /^[a-z][a-z0-9]{0,9}-[0-9]+$/i.test(text) ? text.toUpperCase() : undefined;
  const exactIssue = useIssue(reference);
  const loading = Boolean(
    !appearance &&
      (projects.isLoading || teams.isLoading || recentIssues.isLoading || exactIssue.isLoading),
  );
  const matches = (...parts: string[]) =>
    parts.some((part) => part.toLocaleLowerCase(i18n.locale).includes(needle));
  const reset = (next: string) => {
    setQuery(next);
    setActiveId(undefined);
    if (results.current) results.current.scrollTop = 0;
  };

  const matchingIssues = [
    ...(exactIssue.data ? [exactIssue.data] : []),
    ...(recentIssues.data?.pages.flatMap((page) => page.items) ?? []).filter(
      (issue) => issue.id !== exactIssue.data?.id && matches(issue.key, issue.title),
    ),
  ];
  const issueOptions: Option[] = matchingIssues.slice(0, text ? 12 : 5).map((issue) => ({
    id: `issue-${issue.id}`,
    label: issue.title,
    detail: issue.key,
    icon: CircleDot,
    select: () => onSelectIssue(issue),
  }));
  const actionOptions: Option[] = [
    { id: "new-issue", label: t`New issue`, icon: Plus, select: () => onNewIssue() },
    {
      id: "change-theme",
      label: t`Change the theme`,
      icon: Palette,
      select: () => {
        reset("");
        setAppearance(true);
      },
    },
  ];
  const groups: { label: string; options: Option[] }[] = appearance
    ? [
        {
          label: t`Theme`,
          options: themes
            .filter(({ name }) => matches(name))
            .map(({ id, name }) => ({
              id: `theme-${id}`,
              label: name,
              detail: theme.themeId === id ? t`Current` : undefined,
              icon: Palette,
              select: () => {
                theme.setThemeId(id);
                onClose();
              },
            })),
        },
        {
          label: t`Mode`,
          options: modes
            .filter(({ label }) => matches(i18n._(label)))
            .map(({ id, label, icon }) => ({
              id: `mode-${id}`,
              label: i18n._(label),
              detail: theme.preference === id ? t`Current` : undefined,
              icon,
              select: () => {
                theme.setPreference(id);
                onClose();
              },
            })),
        },
        {
          label: t`Actions`,
          options: [
            {
              id: "back",
              label: t`Back to search`,
              icon: ArrowLeft,
              select: () => {
                reset("");
                setAppearance(false);
              },
            },
          ],
        },
      ]
    : [
        ...(text ? [{ label: t`Issues`, options: issueOptions }] : []),
        {
          label: t`Go to`,
          options: destinations
            .filter(({ label }) => matches(i18n._(label)))
            .map(({ path, label, icon }) => ({
              id: path.slice(1),
              label: i18n._(label),
              icon,
              select: () => {
                onClose();
                void navigate({ to: path });
              },
            })),
        },
        {
          label: t`Projects`,
          options: (projects.data ?? [])
            .filter((project) => matches(project.name, project.key))
            .slice(0, text ? 12 : 5)
            .map((project) => ({
              id: `project-${project.id}`,
              label: project.name,
              detail: project.key,
              icon: Folder,
              select: () => {
                onClose();
                void navigate({ to: "/projects/$projectId", params: { projectId: project.id } });
              },
            })),
        },
        {
          label: t`Teams`,
          options: (teams.data ?? [])
            .filter((team) => matches(team.name, team.key))
            .slice(0, text ? 12 : 5)
            .map((team) => ({
              id: `team-${team.id}`,
              label: team.name,
              detail: team.key,
              icon: Users,
              select: () => {
                onClose();
                void navigate({ to: "/teams/$teamId", params: { teamId: team.id } });
              },
            })),
        },
        ...(!text ? [{ label: t`Recent issues`, options: issueOptions }] : []),
        { label: t`Actions`, options: actionOptions.filter(({ label }) => matches(label)) },
      ];

  const noMatches = groups.every(({ options }) => options.length === 0);
  if (!appearance && text && !loading && noMatches && !reference) {
    groups.push({
      label: t`Actions`,
      options: [
        {
          id: "new-issue-from-search",
          label: t`New issue: ${text}`,
          icon: Plus,
          select: () => onNewIssue(text),
        },
      ],
    });
  }

  const options = groups.flatMap((group) => group.options);
  const active = options.find((option) => option.id === activeId) ?? options[0];
  const optionId = (option: Option) => `${listId}-${option.id}`;
  const status = exactIssue.isLoading
    ? t`Looking up issue key…`
    : loading
      ? t`Loading search results…`
      : !appearance &&
          (recentIssues.isError || exactIssue.isError || projects.isError || teams.isError)
        ? t`Some results could not be loaded.`
        : reference && exactIssue.data === null && !issueOptions.length
          ? t`No visible issue has that key.`
          : !appearance && text && noMatches
            ? t`No matches in recent issues, projects, or teams.`
            : "";

  function handleKeys(event: KeyboardEvent<HTMLInputElement>) {
    if (event.nativeEvent.isComposing || event.altKey || event.metaKey || event.ctrlKey) return;
    if (event.key === "Enter" && active) {
      event.preventDefault();
      active.select();
    } else if ((event.key === "ArrowDown" || event.key === "ArrowUp") && options.length) {
      event.preventDefault();
      const index = active ? options.indexOf(active) : 0;
      const offset = event.key === "ArrowDown" ? 1 : -1;
      const next = options[(index + offset + options.length) % options.length];
      if (!next) return;
      setActiveId(next.id);
      document.getElementById(optionId(next))?.scrollIntoView({ block: "nearest" });
    }
  }

  const inputLabel = appearance
    ? t`Search themes and modes`
    : t`Search issues and teams, or type a command`;

  return (
    <Dialog
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <DialogContent
        initialFocus={input}
        className="gap-0 overflow-hidden p-0 shadow-popover sm:max-w-xl"
        data-testid="command-palette"
      >
        <DialogTitle className="sr-only">{t`Command palette`}</DialogTitle>
        <div className="relative border-b border-border px-2 pt-2 pb-1 pr-11">
          <Search
            aria-hidden
            className="pointer-events-none absolute top-5 left-4 size-4 text-muted-foreground"
          />
          <input
            ref={input}
            type="text"
            role="combobox"
            aria-label={inputLabel}
            aria-autocomplete="list"
            aria-expanded="true"
            aria-controls={listId}
            aria-activedescendant={active && optionId(active)}
            autoComplete="off"
            placeholder={appearance ? inputLabel : t`Search or type a command`}
            value={query}
            onChange={(event) => reset(event.target.value)}
            onKeyDown={handleKeys}
            className="h-10 w-full rounded-md bg-transparent pr-2 pl-8 text-base text-ellipsis placeholder:text-muted-foreground focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none sm:text-sm"
            data-testid="command-palette-input"
          />
        </div>
        <div
          ref={results}
          className="max-h-[min(58dvh,28rem)] overflow-y-auto overscroll-contain px-2 py-1"
        >
          <div id={listId} role="listbox" aria-label={t`Search results`}>
            {groups
              .filter(({ options }) => options.length > 0)
              .map(({ label, options }) => (
                <fieldset key={label} aria-label={label} className="min-w-0 py-1">
                  <p aria-hidden className="section-label px-2 pt-1 pb-0.5">
                    {label}
                  </p>
                  {options.map((option) => (
                    <button
                      type="button"
                      key={option.id}
                      id={optionId(option)}
                      role="option"
                      tabIndex={-1}
                      aria-selected={active?.id === option.id}
                      data-command={option.id}
                      className="flex min-h-11 w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-start hover:bg-accent/50 aria-selected:bg-accent aria-selected:text-accent-foreground sm:min-h-8"
                      onMouseDown={(event) => event.preventDefault()}
                      onClick={option.select}
                    >
                      <option.icon aria-hidden className="size-4 shrink-0 text-muted-foreground" />
                      <span className="min-w-0 flex-1 break-words font-medium">{option.label}</span>
                      {option.detail && (
                        <span className="max-w-[45%] shrink-0 truncate font-mono text-xs text-muted-foreground">
                          {option.detail}
                        </span>
                      )}
                    </button>
                  ))}
                </fieldset>
              ))}
          </div>
          <p
            role="status"
            className={status ? "px-2 py-2 text-xs text-muted-foreground" : "sr-only"}
          >
            {status}
          </p>
        </div>
      </DialogContent>
    </Dialog>
  );
}
