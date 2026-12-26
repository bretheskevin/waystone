import { toast } from "sonner";
import { logUi } from "./api";
import { errorMessage } from "./errors";

// A user action that failed: logged as "<what> failed: <message>" and shown as an error toast.
export function reportFailure(what: string, err: unknown): void {
  const message = errorMessage(err);
  logUi("error", `${what} failed: ${message}`);
  toast.error(message);
}
