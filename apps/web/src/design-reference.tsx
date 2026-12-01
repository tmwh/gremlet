import { Avatar, AvatarFallback } from "@gremlet/ui/components/avatar";
import { Badge } from "@gremlet/ui/components/badge";
import { Button } from "@gremlet/ui/components/button";
import {
  Card,
  CardContent,
  CardDescription,
  CardFooter,
  CardHeader,
  CardTitle,
} from "@gremlet/ui/components/card";
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@gremlet/ui/components/dialog";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuGroup,
  DropdownMenuLabel,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@gremlet/ui/components/dropdown-menu";
import { Input } from "@gremlet/ui/components/input";
import { Label } from "@gremlet/ui/components/label";
import { Separator } from "@gremlet/ui/components/separator";
import {
  Sheet,
  SheetClose,
  SheetContent,
  SheetDescription,
  SheetFooter,
  SheetHeader,
  SheetTitle,
  SheetTrigger,
} from "@gremlet/ui/components/sheet";
import {
  Sidebar,
  SidebarContent,
  SidebarGroup,
  SidebarGroupLabel,
  SidebarMenu,
  SidebarMenuButton,
  SidebarMenuItem,
} from "@gremlet/ui/components/sidebar";
import { Skeleton } from "@gremlet/ui/components/skeleton";
import {
  Table,
  TableBody,
  TableCaption,
  TableCell,
  TableHead,
  TableHeader,
  TableRow,
} from "@gremlet/ui/components/table";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@gremlet/ui/components/tabs";
import { Tooltip, TooltipContent, TooltipTrigger } from "@gremlet/ui/components/tooltip";
import { AgentAvatar } from "@gremlet/ui/gremlet/agent-avatar";
import { Trans, useLingui } from "@lingui/react/macro";
import { type ReactNode, useId, useState } from "react";
import { toast } from "sonner";

const overline = "font-mono text-xs font-medium tracking-wider uppercase";
const specimenLabel = `${overline} text-muted-foreground`;
const statuses = ["todo", "in-progress", "in-review"] as const;

function Chapter({
  number,
  title,
  children,
}: {
  number: string;
  title: ReactNode;
  children: ReactNode;
}) {
  const heading = useId();

  return (
    <section aria-labelledby={heading} className="flex min-w-0 flex-col gap-4">
      <div className="flex items-baseline gap-3">
        <span aria-hidden="true" className={`${overline} text-primary`}>
          {number}
        </span>
        <h2 id={heading} className="text-xl font-semibold tracking-tight">
          {title}
        </h2>
        <Separator aria-hidden="true" className="ml-1 data-horizontal:w-auto grow self-center" />
      </div>
      {children}
    </section>
  );
}

export function DesignReference() {
  const { t } = useLingui();
  const issueInput = useId();
  const [savedTitle, setSavedTitle] = useState<string>();
  const [draft, setDraft] = useState<string>();
  const [status, setStatus] = useState<(typeof statuses)[number]>("in-progress");
  const [destination, setDestination] = useState<"issues" | "teams">("issues");
  const [loading, setLoading] = useState(true);
  const title = savedTitle ?? t`Review the release checklist`;
  const issueTitle = draft ?? title;
  const statusLabels = {
    todo: t`To do`,
    "in-progress": t`In progress`,
    "in-review": t`In review`,
  };
  const roster = [
    { id: "OPS-12", title, team: t`Operations`, status },
    {
      id: "ENG-08",
      title: t`Check the worker build`,
      team: t`Engineering`,
      status: "in-review",
    },
    {
      id: "RES-03",
      title: t`Summarize provider updates`,
      team: t`Research`,
      status: "todo",
    },
  ] as const;

  return (
    <div className="@container mx-auto w-full min-w-0 max-w-6xl space-y-9 px-4 py-8 sm:px-6 lg:px-8">
      <header className="overflow-hidden rounded-xl border border-border bg-card text-card-foreground">
        <div className="flex flex-wrap items-center justify-between gap-x-4 gap-y-2 border-b border-border bg-muted/45 px-5 py-3 sm:px-7">
          <p className={`${overline} flex items-center gap-2 text-primary`}>
            <span aria-hidden="true" className="size-1.5 rounded-full bg-primary" />
            <Trans>Gremlet design system</Trans>
          </p>
          <p className={specimenLabel}>
            <Trans>M0 · Foundations</Trans>
          </p>
        </div>
        <div className="px-5 py-7 sm:px-7 sm:py-9">
          <h1 className="font-display text-3xl font-semibold tracking-tight sm:text-4xl">
            <Trans>Component reference</Trans>
          </h1>
          <p className="mt-2 max-w-xl text-sm leading-relaxed text-muted-foreground sm:text-base">
            <Trans>
              Try the building blocks of the Gremlet workspace. Changes affect only this preview.
            </Trans>
          </p>
        </div>
      </header>

      <div className="grid gap-x-4 gap-y-7 @3xl:grid-cols-2">
        <Chapter number="01" title={<Trans>Controls</Trans>}>
          <Card className="grow">
            <CardHeader>
              <CardTitle>
                <h3>
                  <Trans>Edit an issue</Trans>
                </h3>
              </CardTitle>
              <CardDescription>
                <Trans>Card, label, input, and button</Trans>
              </CardDescription>
            </CardHeader>
            <CardContent>
              <form
                className="space-y-4"
                onSubmit={(event) => {
                  event.preventDefault();
                  const nextTitle = issueTitle.trim();
                  if (!nextTitle || nextTitle === title) return;
                  setSavedTitle(nextTitle);
                  setDraft(undefined);
                }}
              >
                <div className="space-y-2">
                  <Label htmlFor={issueInput}>
                    <Trans>Issue title</Trans>
                  </Label>
                  <Input
                    id={issueInput}
                    maxLength={100}
                    value={issueTitle}
                    onChange={(event) => setDraft(event.target.value)}
                    required
                  />
                </div>
                <div className="flex flex-wrap gap-2">
                  <Button
                    type="submit"
                    disabled={!issueTitle.trim() || issueTitle.trim() === title}
                  >
                    <Trans>Save title</Trans>
                  </Button>
                  <Button type="button" variant="outline" onClick={() => setDraft(undefined)}>
                    <Trans>Reset</Trans>
                  </Button>
                </div>
              </form>
            </CardContent>
            <CardFooter
              aria-live="polite"
              className="mt-auto flex flex-wrap items-center justify-between gap-2 border-t border-border"
            >
              <p className="min-w-0 text-sm wrap-break-word">
                <span className="mr-2 font-mono text-xs text-muted-foreground">OPS-12</span>
                {title}
              </p>
              <Badge variant="secondary">{statusLabels[status]}</Badge>
            </CardFooter>
          </Card>
        </Chapter>

        <Chapter number="02" title={<Trans>Overlays</Trans>}>
          <Card className="grow">
            <CardContent className="grid gap-x-3 gap-y-4 @sm:grid-cols-2">
              <div className="space-y-2">
                <p className={specimenLabel}>
                  <Trans>Dialog</Trans>
                </p>
                <Dialog>
                  <DialogTrigger render={<Button variant="outline" />}>
                    <Trans>Request review</Trans>
                  </DialogTrigger>
                  <DialogContent showCloseButton={false}>
                    <DialogHeader>
                      <DialogTitle>
                        <Trans>Request a review?</Trans>
                      </DialogTitle>
                      <DialogDescription className="wrap-break-word">
                        <Trans>This moves {title} to In review in the example table.</Trans>
                      </DialogDescription>
                    </DialogHeader>
                    <DialogFooter>
                      <DialogClose render={<Button variant="outline" />}>
                        <Trans>Cancel</Trans>
                      </DialogClose>
                      <DialogClose render={<Button />} onClick={() => setStatus("in-review")}>
                        <Trans>Confirm</Trans>
                      </DialogClose>
                    </DialogFooter>
                  </DialogContent>
                </Dialog>
              </div>
              <div className="space-y-2">
                <p className={specimenLabel}>
                  <Trans>Dropdown menu</Trans>
                </p>
                <DropdownMenu>
                  <DropdownMenuTrigger render={<Button variant="outline" />}>
                    <Trans>Change status</Trans> <span aria-hidden="true">▾</span>
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="start">
                    <DropdownMenuGroup>
                      <DropdownMenuLabel>
                        <Trans>Issue status</Trans>
                      </DropdownMenuLabel>
                      <DropdownMenuRadioGroup
                        value={status}
                        onValueChange={(next) => {
                          const selected = statuses.find((value) => value === next);
                          if (selected) setStatus(selected);
                        }}
                      >
                        {statuses.map((value) => (
                          <DropdownMenuRadioItem key={value} value={value} closeOnClick>
                            {statusLabels[value]}
                          </DropdownMenuRadioItem>
                        ))}
                      </DropdownMenuRadioGroup>
                    </DropdownMenuGroup>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              <div className="space-y-2">
                <p className={specimenLabel}>
                  <Trans>Tooltip</Trans>
                </p>
                <Tooltip>
                  <TooltipTrigger render={<Button variant="outline" />}>
                    <Trans>About this issue</Trans>
                  </TooltipTrigger>
                  <TooltipContent>
                    <Trans>OPS-12 belongs to Operations.</Trans>
                  </TooltipContent>
                </Tooltip>
              </div>
              <div className="space-y-2">
                <p className={specimenLabel}>
                  <Trans>Sonner</Trans>
                </p>
                <Button
                  variant="outline"
                  onClick={() => toast.success(t`Preview notification sent`)}
                >
                  <Trans>Show toast</Trans>
                </Button>
              </div>
              <div className="space-y-2">
                <p className={specimenLabel}>
                  <Trans>Sheet</Trans>
                </p>
                <Sheet>
                  <SheetTrigger render={<Button variant="outline" />}>
                    <Trans>View issue details</Trans>
                  </SheetTrigger>
                  <SheetContent showCloseButton={false}>
                    <SheetHeader>
                      <SheetTitle className="wrap-break-word">{title}</SheetTitle>
                      <SheetDescription>
                        <Trans>OPS-12 · Operations</Trans>
                      </SheetDescription>
                    </SheetHeader>
                    <div className="px-4">
                      <Badge variant="secondary">{statusLabels[status]}</Badge>
                    </div>
                    <SheetFooter className="mt-0 items-start">
                      <SheetClose render={<Button variant="outline" />}>
                        <Trans>Close details</Trans>
                      </SheetClose>
                    </SheetFooter>
                  </SheetContent>
                </Sheet>
              </div>
            </CardContent>
          </Card>
        </Chapter>
      </div>

      <Chapter number="03" title={<Trans>Navigation</Trans>}>
        <div className="grid gap-4 @2xl:grid-cols-2">
          <Card className="h-full">
            <CardHeader>
              <CardTitle>
                <h3>
                  <Trans>Sidebar and separator</Trans>
                </h3>
              </CardTitle>
              <CardDescription>
                <Trans>Pick an area of the sample workspace.</Trans>
              </CardDescription>
            </CardHeader>
            <CardContent>
              <Sidebar
                collapsible="none"
                className="h-auto w-full max-w-xs rounded-lg border border-sidebar-border"
              >
                <SidebarContent>
                  <SidebarGroup>
                    <SidebarGroupLabel className={overline}>
                      <Trans>Workspace</Trans>
                    </SidebarGroupLabel>
                    <SidebarMenu>
                      <SidebarMenuItem>
                        <SidebarMenuButton
                          type="button"
                          isActive={destination === "issues"}
                          aria-pressed={destination === "issues"}
                          onClick={() => setDestination("issues")}
                        >
                          <Trans>Issues</Trans>
                        </SidebarMenuButton>
                      </SidebarMenuItem>
                      <SidebarMenuItem>
                        <SidebarMenuButton
                          type="button"
                          isActive={destination === "teams"}
                          aria-pressed={destination === "teams"}
                          onClick={() => setDestination("teams")}
                        >
                          <Trans>Teams</Trans>
                        </SidebarMenuButton>
                      </SidebarMenuItem>
                    </SidebarMenu>
                  </SidebarGroup>
                </SidebarContent>
                <Separator className="bg-sidebar-border" />
                <p aria-live="polite" className="px-3 py-2 text-xs">
                  {destination === "issues" ? (
                    <Trans>Viewing issues</Trans>
                  ) : (
                    <Trans>Viewing teams</Trans>
                  )}
                </p>
              </Sidebar>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>
                <h3>
                  <Trans>Tabs</Trans>
                </h3>
              </CardTitle>
              <CardDescription>
                <Trans>Switch views without leaving the issue.</Trans>
              </CardDescription>
            </CardHeader>
            <CardContent>
              <Tabs defaultValue="overview">
                <TabsList aria-label={t`Issue views`}>
                  <TabsTrigger value="overview">
                    <Trans>Overview</Trans>
                  </TabsTrigger>
                  <TabsTrigger value="activity">
                    <Trans>Activity</Trans>
                  </TabsTrigger>
                </TabsList>
                <TabsContent
                  value="overview"
                  className="mt-2 rounded-lg border bg-muted/35 p-3 focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <p className="font-medium wrap-break-word">{title}</p>
                  <p className="mt-1 text-muted-foreground">
                    <Trans>Assigned to Operations.</Trans>
                  </p>
                </TabsContent>
                <TabsContent
                  value="activity"
                  className="mt-2 rounded-lg border bg-muted/35 p-3 focus-visible:ring-2 focus-visible:ring-ring"
                >
                  <p className="font-medium">
                    <Trans>Current status</Trans>
                  </p>
                  <p className="mt-1 text-muted-foreground">{statusLabels[status]}</p>
                </TabsContent>
              </Tabs>
            </CardContent>
          </Card>
        </div>
      </Chapter>

      <Chapter number="04" title={<Trans>Data and states</Trans>}>
        <div className="grid gap-4 @3xl:grid-cols-[minmax(0,2fr)_minmax(0,1fr)]">
          <Card className="min-w-0">
            <CardHeader>
              <CardTitle>
                <h3>
                  <Trans>Table and badges</Trans>
                </h3>
              </CardTitle>
              <CardDescription>
                <Trans>A sample list of team assignments.</Trans>
              </CardDescription>
            </CardHeader>
            <CardContent>
              <Table className="table-fixed">
                <TableCaption className="sr-only">
                  <Trans>Example issue list</Trans>
                </TableCaption>
                <TableHeader>
                  <TableRow>
                    <TableHead scope="col" className="w-[65%] sm:w-1/2">
                      <Trans>Issue</Trans>
                    </TableHead>
                    <TableHead scope="col" className="w-1/4 max-sm:hidden">
                      <Trans>Team</Trans>
                    </TableHead>
                    <TableHead scope="col" className="w-[35%] sm:w-1/4">
                      <Trans>Status</Trans>
                    </TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody>
                  {roster.map((issue) => (
                    <TableRow key={issue.id}>
                      <TableCell className="wrap-break-word whitespace-normal">
                        <span className="block font-mono text-xs text-muted-foreground">
                          {issue.id}
                        </span>
                        {issue.title}
                        <span className="block text-xs text-muted-foreground sm:hidden">
                          {issue.team}
                        </span>
                      </TableCell>
                      <TableCell className="wrap-break-word whitespace-normal max-sm:hidden">
                        {issue.team}
                      </TableCell>
                      <TableCell className="whitespace-normal">
                        <Badge
                          className="h-auto min-h-5 whitespace-normal"
                          variant={
                            issue.status === "in-progress"
                              ? "default"
                              : issue.status === "in-review"
                                ? "secondary"
                                : "outline"
                          }
                        >
                          {statusLabels[issue.status]}
                        </Badge>
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            </CardContent>
          </Card>
          <Card>
            <CardHeader>
              <CardTitle>
                <h3>
                  <Trans>Avatars and skeleton</Trans>
                </h3>
              </CardTitle>
              <CardDescription>
                <Trans>Identity, fallback, and loading states.</Trans>
              </CardDescription>
            </CardHeader>
            <CardContent className="space-y-4">
              <ul className="flex flex-wrap gap-4 text-xs text-muted-foreground">
                <li className="flex items-center gap-2">
                  <AgentAvatar name="Moss" /> <Trans>Agent</Trans>
                </li>
                <li className="flex items-center gap-2">
                  <Avatar aria-hidden="true">
                    <AvatarFallback>JT</AvatarFallback>
                  </Avatar>{" "}
                  <Trans>Member</Trans>
                </li>
              </ul>
              <Separator />
              <div className="flex min-h-9 items-center gap-2" role="status">
                {loading ? (
                  <>
                    <span className="sr-only">
                      <Trans>Loading worker details</Trans>
                    </span>
                    <Skeleton
                      aria-hidden="true"
                      className="size-8 bg-accent motion-reduce:animate-none"
                    />
                    <div aria-hidden="true" className="space-y-1.5">
                      <Skeleton className="h-3 w-24 bg-accent motion-reduce:animate-none" />
                      <Skeleton className="h-2 w-16 bg-accent motion-reduce:animate-none" />
                    </div>
                  </>
                ) : (
                  <div className="text-xs">
                    <p className="font-medium">
                      <Trans>Release worker</Trans>
                    </p>
                    <p className="text-muted-foreground">
                      <Trans>Connected</Trans>
                    </p>
                  </div>
                )}
              </div>
              <Button variant="outline" size="sm" onClick={() => setLoading((value) => !value)}>
                {loading ? <Trans>Show loaded state</Trans> : <Trans>Show loading state</Trans>}
              </Button>
            </CardContent>
          </Card>
        </div>
      </Chapter>
    </div>
  );
}
