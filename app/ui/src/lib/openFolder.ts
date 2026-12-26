import { toast } from "sonner";
import { api, logUi } from "./api";
import { errorMessage } from "./errors";

// Opens a folder in the system file manager; a failure is logged and shown as a toast.
export function openFolder(path: string): void {
  api.openPath(path).catch((err) => {
    logUi("error", `opening ${path} failed: ${errorMessage(err)}`);
    toast.error(errorMessage(err));
  });
}
