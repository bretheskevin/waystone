import { toast } from "sonner";
import { logUi } from "./api";
import { errorMessage, toCommandError } from "./errors";

// A user action that failed: logged as "<what> failed: <message>" and shown as an error toast.
export function reportFailure(what: string, err: unknown): void {
  const message = errorMessage(err);
  logUi("error", `${what} failed: ${message}`);
  toast.error(message);
}

// A rejected form command, logged as "<what> (code=…): <message>": an `invalid` one is shown on the
// form by `showInvalid`, anything else as an error toast.
export function reportRejection(what: string, err: unknown, showInvalid: (message: string) => void): void {
  const e = toCommandError(err);
  logUi("warn", `${what} (code=${e.code}): ${e.message}`);
  if (e.code === "invalid") showInvalid(errorMessage(e));
  else toast.error(errorMessage(e));
}
