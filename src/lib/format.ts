/** Formats a byte count into a concise human-readable MB or GB label. */
export function formatBytes(bytes: number, mbDecimals = 1): string {
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  return `${(bytes / (1024 * 1024)).toFixed(mbDecimals)} MB`;
}
