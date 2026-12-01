import { createFileRoute } from "@tanstack/react-router";
import { MemberSettings } from "../members/member-settings";

export const Route = createFileRoute("/_workspace/settings/members")({ component: MemberSettings });
