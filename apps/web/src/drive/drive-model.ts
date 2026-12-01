import type { components } from "@gremlet/api-client";
import { blobType } from "../issue-view/attachment-type";

type Schemas = components["schemas"];
export type DriveFile = Schemas["DriveFile"];
export type DriveFileVersion = Schemas["DriveFileVersion"];
export type DriveFileContent = Schemas["DriveFileContent"];
export type DriveListing = Schemas["DriveListing"];
export type DriveAuthor = Schemas["Author"];
export type Provenance = Schemas["Provenance"];

export const reservedFolders = ["rules", "skills", "memory"] as const;

/** The text above this size is not shown in the page; it is downloaded. */
export const shownLimitBytes = 1024 * 1024;

/** Sizes in units of 1024, as the page says them. */
export function formatSize(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  const round = (value: number) => (Math.round(value * 10) / 10).toString();
  if (bytes < 1024 * 1024) return `${round(bytes / 1024)} KB`;
  return `${round(bytes / (1024 * 1024))} MB`;
}

export type FolderEntries = {
  folders: { name: string; prefix: string; count: number }[];
  files: DriveFile[];
};

/** The folders and files directly under a prefix, made from a listing: a folder is a prefix of paths. */
export function entriesOf(files: DriveFile[], prefix: string): FolderEntries {
  const folders = new Map<string, number>();
  const direct: DriveFile[] = [];
  for (const file of files) {
    if (!file.path.startsWith(prefix)) continue;
    const rest = file.path.slice(prefix.length);
    const slash = rest.indexOf("/");
    if (slash === -1) direct.push(file);
    else folders.set(rest.slice(0, slash), (folders.get(rest.slice(0, slash)) ?? 0) + 1);
  }
  return {
    folders: [...folders]
      .map(([name, count]) => ({ name, prefix: `${prefix}${name}/`, count }))
      .sort((a, b) => a.name.localeCompare(b.name)),
    files: direct.sort((a, b) => a.path.localeCompare(b.path)),
  };
}

export const fileName = (path: string) => path.slice(path.lastIndexOf("/") + 1);

export function isMarkdownFile(file: Pick<DriveFile, "path" | "media_type">) {
  return file.media_type === "text/markdown" || /\.(md|markdown|mdx)$/i.test(file.path);
}

/** The folders of a path, each with its prefix, for a breadcrumb. */
export function crumbs(path: string) {
  const names = path.split("/").filter(Boolean);
  return names.map((name, index) => ({ name, prefix: `${names.slice(0, index + 1).join("/")}/` }));
}

/** The bytes of a file as a blob for download, typed only as a type that is safe in a blob: a page or a script never is. */
export function downloadBlob(content: DriveFileContent) {
  const bytes =
    content.text !== null && content.text !== undefined
      ? new TextEncoder().encode(content.text)
      : Uint8Array.from(atob(content.content_base64 ?? ""), (char) => char.charCodeAt(0));
  return new Blob([bytes], { type: blobType(content.file.media_type) });
}
