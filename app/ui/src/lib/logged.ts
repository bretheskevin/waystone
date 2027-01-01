import { logUi } from "./api";
import { errorMessage } from "./errors";

// A query's fetch, logged: what it found (`describe`) or why it failed, prefixed with `what`.
export async function loggedFetch<T>(what: string, fetch: () => Promise<T>, describe: (value: T) => string): Promise<T> {
  try {
    const value = await fetch();
    logUi("info", `${what}: ${describe(value)}`);
    return value;
  } catch (err) {
    logUi("warn", `${what}: failed: ${errorMessage(err)}`);
    throw err;
  }
}
