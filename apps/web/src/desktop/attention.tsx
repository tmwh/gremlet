import { Button } from "@gremlet/ui/components/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@gremlet/ui/components/dialog";
import { Trans } from "@lingui/react/macro";
import { useNavigate } from "@tanstack/react-router";
import { useContext, useEffect, useState } from "react";
import { ApiSessionContext } from "../api-session";
import { hostBridge } from "../host-bridge";
import { useNotificationCount, useNotifications } from "../inbox/notifications-api";
import { getInstanceUrl } from "../instance-config";
import { useIssueList } from "../use-issue-list";
import { desktop } from "./api";
import { asIssueKey, attentionReport } from "./attention-report";

/**
 * The desktop app's link between the signed-in web app and the shell. It reads
 * the inbox and the issues in work the way the rest of the app does, tells the
 * shell, and answers the shell's two requests: open an issue, and ask whether
 * to quit while work is going on. The window's page keeps running while the
 * window is hidden, so this is what raises a notification with no window open.
 */
export function DesktopAttention() {
  const session = useContext(ApiSessionContext);
  const navigate = useNavigate();
  const asks = useNotifications("action_required").data;
  const count = useNotificationCount().data;
  const working = useIssueList(getInstanceUrl(), session, { status: "in_progress" }).data;
  const [quitting, setQuitting] = useState(false);

  const report =
    asks && count && working
      ? JSON.stringify(
          attentionReport(
            asks.pages.flatMap((page) => page.items),
            count.action_required,
            working.pages[0]?.items.length ?? 0,
          ),
        )
      : undefined;

  useEffect(() => {
    if (report) void desktop.reportAttention(JSON.parse(report)).catch(() => undefined);
  }, [report]);

  useEffect(() => {
    const unlisten = [
      hostBridge.listen("open-issue", (key) => {
        const issue = asIssueKey(key);
        if (issue) void navigate({ to: "/issues", search: { issue } });
      }),
      hostBridge.listen("quit-requested", () => setQuitting(true)),
    ];
    return () => {
      for (const stop of unlisten) void stop.then((off) => off());
    };
  }, [navigate]);

  return (
    <Dialog open={quitting} onOpenChange={setQuitting}>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>
            <Trans>Quit Gremlet?</Trans>
          </DialogTitle>
          <DialogDescription>
            <Trans>
              Teams are working. Quitting stops this computer's worker, so any run on it stops too.
            </Trans>
          </DialogDescription>
        </DialogHeader>
        <DialogFooter>
          <Button variant="outline" onClick={() => setQuitting(false)}>
            <Trans>Keep working</Trans>
          </Button>
          <Button variant="destructive" onClick={() => void desktop.quitApp()}>
            <Trans>Quit</Trans>
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
