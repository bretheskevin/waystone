import { api } from "./api";
import { reportFailure } from "./notify";

// Opens a folder in the system file manager; a failure is logged and shown as a toast.
export function openFolder(path: string): void {
  api.openPath(path).catch((err) => reportFailure(`opening ${path}`, err));
}
