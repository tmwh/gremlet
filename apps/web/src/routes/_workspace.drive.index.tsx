import { createFileRoute } from "@tanstack/react-router";
import { DrivePage } from "../drive/drive-page";

export const Route = createFileRoute("/_workspace/drive/")({
  component: () => <DrivePage search={{}} />,
});
