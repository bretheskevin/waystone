export function validateServerUrl(url: string): string | null {
  const v = url.trim();
  if (!v) return "Enter the address of your WebDAV server.";
  if (!/^https?:\/\//i.test(v)) return "The address must start with http:// or https://.";
  return null;
}
