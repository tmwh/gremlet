const bodies = [
  "M3 3h6v1h1v1h1v5H9v1H3v-1H1V5h1V4h1Z",
  "M2 4h8v1h1v4h-1v1H8v1H4v-1H2V9H1V5h1Z",
  "M4 3h4v1h2v1h1v4h-1v1H9v1H3v-1H2V9H1V5h1V4h2Z",
];
const ears = [
  "M0 2h1v1h1v1h1v2H0ZM12 2h-1v1h-1v1H9v2h3Z",
  "M1 1h1v2h1v2H0V2h1Zm10 0h-1v2H9v2h3V2h-1Z",
  "M0 5h2v1h1v2H1V7H0Zm12 0h-2v1H9v2h2V7h1Z",
];
const palettes = [
  "bg-secondary fill-primary",
  "bg-primary/10 fill-primary",
  "bg-muted fill-foreground",
];

export function Gremlin({ seed, size = "small" }: { seed: string; size?: "small" | "large" }) {
  let hash = 2166136261;
  for (let i = 0; i < seed.length; i++) hash = Math.imul(hash ^ seed.charCodeAt(i), 16777619);
  const eyeY = 5 + ((hash >>> 9) % 2);
  return (
    <svg
      aria-hidden
      className={`shrink-0 rounded-md p-1 ${size === "large" ? "size-12" : "size-8"} ${palettes[(hash >>> 16) % palettes.length]}`}
      viewBox="-1 0 14 13"
      shapeRendering="crispEdges"
    >
      <path d={bodies[(hash >>> 0) % bodies.length]} />
      <path d={ears[(hash >>> 5) % ears.length]} className="opacity-80" />
      <path d={`M3 ${eyeY}h2v2H3Zm4 0h2v2H7ZM5 9h2v1H5Z`} className="fill-background" />
      <path d={`M4 ${eyeY + 1}h1v1H4Zm3 0h1v1H7Z`} />
    </svg>
  );
}
