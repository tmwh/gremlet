import type { MessageDescriptor } from "@lingui/core";
import { msg } from "@lingui/core/macro";

/** What a person reads when the platform refuses a path, for the refusals it words with a code up front. */
export function pathProblem(detail: string): MessageDescriptor | null {
  if (detail.startsWith("lookalike_path")) {
    const taken = /differs from (\S+) only/.exec(detail)?.[1] ?? "";
    return msg`That name is too close to ${taken}, which is already here: it differs only by case, width or an invisible character. Use that spelling or pick another name.`;
  }
  if (detail.startsWith("path_conflict"))
    return msg`A file and a folder cannot take the same place. Pick another name, or another folder.`;
  if (detail.startsWith("reserved_path"))
    return msg`Rules, skills and memory are kept by the platform and are not written here. Pick another folder.`;
  if (detail.startsWith("path "))
    return msg`That path is not allowed. Use names that are not blank, do not end in a dot or a space, and have no backslash.`;
  return null;
}
