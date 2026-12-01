export type DriveScope = "organization" | "project" | "team" | "member";

export type DriveTarget = { scope: DriveScope; scopeId?: string };

/** A Drive, and a folder or a file in it. A folder's path is empty or ends with a slash. */
export type DriveAddress = DriveTarget & { path: string; folder: boolean };

const scopes: DriveScope[] = ["organization", "project", "team", "member"];

const decode = (segment: string) => {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
};

/** /drive/organization/reports/ is a folder; /drive/project/prj_1/reports/plan.md is a file. */
export function parseAddress(pathname: string): DriveAddress | null {
  const segments = pathname.replace(/^\/drive\/?/, "").split("/");
  const scope = scopes.find((candidate) => candidate === segments[0]);
  if (!scope) return null;
  const takesId = scope === "project" || scope === "team";
  const scopeId = takesId ? segments[1] : undefined;
  if (takesId && !scopeId) return null;
  const rest = segments.slice(takesId ? 2 : 1);
  const folder = rest.length === 0 || rest.at(-1) === "";
  const path = rest.filter(Boolean).map(decode).join("/");
  return {
    scope,
    ...(scopeId ? { scopeId } : {}),
    path: folder && path ? `${path}/` : path,
    folder,
  };
}

export function addressOf(
  target: DriveTarget,
  path = "",
  folder = path === "" || path.endsWith("/"),
) {
  const head = ["/drive", target.scope, ...(target.scopeId ? [target.scopeId] : [])].join("/");
  const rest = path.split("/").filter(Boolean).map(encodeURIComponent).join("/");
  return rest ? `${head}/${rest}${folder ? "/" : ""}` : `${head}/`;
}

export const sameTarget = (a: DriveTarget, b: DriveTarget) =>
  a.scope === b.scope && (a.scopeId ?? null) === (b.scopeId ?? null);
