import { createFileRoute } from "@tanstack/react-router";
import { WorkerPage } from "../workers/worker-page";

export const Route = createFileRoute("/_workspace/workers/$workerId")({
  component: WorkerRoute,
});

function WorkerRoute() {
  const { workerId } = Route.useParams();
  return <WorkerPage key={workerId} workerId={workerId} />;
}
