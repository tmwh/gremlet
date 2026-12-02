import { useQuery } from "@tanstack/react-query";
import { getInstanceUrl } from "../instance-config";

/** The instance's own version, from its health answer, for the install command. */
export function useInstanceVersion() {
  const origin = getInstanceUrl()?.origin;
  const query = useQuery({
    queryKey: ["instance-version", origin],
    enabled: Boolean(origin),
    retry: false,
    staleTime: Infinity,
    queryFn: async ({ signal }) => {
      const response = await fetch(`${origin}/healthz`, { signal });
      const body = (await response.json()) as { version?: string };
      return body.version ?? null;
    },
  });
  return query.data ?? null;
}
