import { createFileRoute, Navigate } from "@tanstack/react-router";
import { AuthStatus } from "../auth-page";
import { useWebAuth } from "../web-auth";
import { Workspace } from "../workspace";

export const Route = createFileRoute("/_workspace")({
  validateSearch: (search): { dialog?: "new-issue" | "palette" } =>
    search.dialog === "new-issue" || search.dialog === "palette" ? { dialog: search.dialog } : {},
  component: WorkspaceRoute,
});

function WorkspaceRoute() {
  const auth = useWebAuth();
  if (!auth || auth.state.kind === "signed-in") return <Workspace />;
  if (auth.state.kind === "setup") return <Navigate to="/setup" replace />;
  if (auth.state.kind === "signed-out") return <Navigate to="/sign-in" replace />;
  return <AuthStatus offline={auth.state.kind === "error"} retry={auth.retry} />;
}
