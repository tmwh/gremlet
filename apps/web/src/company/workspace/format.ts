// A repository's name from its remote: host and path, or the last two folders of a local path.
export function repositoryLabel(remote: string, fallback: string) {
  const folders = (path: string) => path.split("/").filter(Boolean).slice(-2).join("/") || fallback;
  if (!remote.includes("://")) {
    const scp = /^(?:[^@/\s]+@)?([\w.-]+):([^?#\s]+)$/.exec(remote);
    return scp ? `${scp[1]}/${scp[2]}` : folders(remote);
  }
  try {
    const { host, pathname } = new URL(remote);
    return host ? host + pathname : folders(pathname);
  } catch {
    return fallback;
  }
}

export function formatBytes(bytes: number, locale: string) {
  const units = ["byte", "kilobyte", "megabyte", "gigabyte", "terabyte"] as const;
  let index = 0;
  while (bytes >= 1000 && index < units.length - 1) {
    bytes /= 1000;
    index++;
  }
  return new Intl.NumberFormat(locale, {
    style: "unit",
    unit: units[index],
    maximumFractionDigits: 2,
  }).format(bytes);
}

export function formatDuration(milliseconds: number, locale: string) {
  const unit = (value: number, name: "millisecond" | "second" | "minute" | "hour") =>
    new Intl.NumberFormat(locale, {
      style: "unit",
      unit: name,
      maximumFractionDigits: 1,
    }).format(value);
  if (milliseconds < 1000) return unit(milliseconds, "millisecond");
  if (milliseconds < 60000) return unit(milliseconds / 1000, "second");
  const seconds = Math.round(milliseconds / 1000);
  if (seconds < 3600) {
    const parts = [unit(Math.floor(seconds / 60), "minute")];
    if (seconds % 60) parts.push(unit(seconds % 60, "second"));
    return parts.join(" ");
  }
  const parts = [unit(Math.floor(seconds / 3600), "hour")];
  if (seconds % 3600 >= 60) parts.push(unit(Math.floor((seconds % 3600) / 60), "minute"));
  return parts.join(" ");
}
