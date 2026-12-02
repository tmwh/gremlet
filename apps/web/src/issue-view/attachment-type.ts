/** The only types shown as a picture, and linked to as one. Everything else is a download. */
const inlineImageTypes = new Set(["image/png", "image/jpeg", "image/gif", "image/webp"]);

const essence = (mediaType: string) => mediaType.split(";")[0]?.trim().toLowerCase() ?? "";

export const isInlineImage = (mediaType: string) => inlineImageTypes.has(essence(mediaType));

/**
 * The type a file's blob is given. A blob: document has the app's origin, so a type a browser would
 * run as a page, such as SVG or HTML, must never reach a blob; those files stay plain bytes.
 */
export const blobType = (mediaType: string) =>
  isInlineImage(mediaType) ? essence(mediaType) : "application/octet-stream";
