import { msg } from "@lingui/core/macro";
import {
  ChartNoAxesColumn,
  CircleDot,
  FolderKanban,
  Inbox,
  Server,
  Settings,
  Users,
} from "lucide-react";

export const surfaces = {
  inbox: {
    path: "/inbox",
    label: msg`Inbox`,
    icon: Inbox,
    description: msg`Requests, approvals, and updates that need your attention.`,
    emptyTitle: msg`You're all caught up`,
    emptyBody: msg`When a team needs your input or finishes work for you to review, it will appear here.`,
  },
  issues: {
    path: "/issues",
    label: msg`Issues`,
    icon: CircleDot,
    description: msg`Track work from the first conversation to the final deliverable.`,
    emptyTitle: msg`No issues yet`,
    emptyBody: msg`Work assigned to a team will appear here with its conversation, runs, and deliverables.`,
  },
  teams: {
    path: "/teams",
    label: msg`Teams`,
    icon: Users,
    description: msg`Manage the teams that take on work in this workspace.`,
    emptyTitle: msg`No teams yet`,
    emptyBody: msg`Your team leads and their rosters will appear here once teams are set up.`,
  },
  workers: {
    path: "/workers",
    label: msg`Workers`,
    icon: Server,
    description: msg`See the machines your teams can run on.`,
    emptyTitle: msg`No workers connected`,
    emptyBody: msg`Connected workers will appear here with their status and capacity.`,
  },
  projects: {
    path: "/projects",
    label: msg`Projects`,
    icon: FolderKanban,
    description: msg`Organize the context and resources teams need to do their work.`,
    emptyTitle: msg`No projects yet`,
    emptyBody: msg`Projects bring issues, instructions, environments, and optional repositories together.`,
  },
  usage: {
    path: "/usage",
    label: msg`Usage`,
    icon: ChartNoAxesColumn,
    description: msg`Review activity and spending across your teams.`,
    emptyTitle: msg`No usage recorded`,
    emptyBody: msg`Activity and costs will appear here after your teams run their first issues.`,
  },
  settings: {
    path: "/settings",
    label: msg`Settings`,
    icon: Settings,
    description: msg`Manage your preferences and workspace configuration.`,
    emptyTitle: msg`No workspace settings yet`,
    emptyBody: msg`You can already change your appearance from the theme menu in the header.`,
  },
} as const;
