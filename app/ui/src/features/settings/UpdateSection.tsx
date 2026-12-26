import { useIsMutating } from "@tanstack/react-query";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { useSyncing } from "@/features/sync/syncStore";
import { api, logUi } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import type { UpdateInfo, UpdateProgress } from "@/lib/types";

type State =
  | { step: "idle" }
  | { step: "checking" }
  | { step: "checked"; info: UpdateInfo }
  | { step: "installing"; version: string; progress: UpdateProgress | null }
  | { step: "failed"; message: string };

function percent(p: UpdateProgress | null): number | null {
  if (!p || !p.total) return null;
  return Math.min(100, Math.round((p.downloaded / p.total) * 100));
}

export function UpdateSection({ version }: { version: string }) {
  const [state, setState] = useState<State>({ step: "idle" });
  // The restart would cut a running sync, conflict resolution or restore off mid-write.
  const syncing = useSyncing();
  const mutating = useIsMutating() > 0;
  const writing = syncing || mutating;

  const check = async () => {
    setState({ step: "checking" });
    logUi("info", "update check started");
    try {
      const info = await api.checkUpdate();
      logUi("info", `update check done (available=${info.available})`);
      setState({ step: "checked", info });
    } catch (err) {
      logUi("error", `update check failed: ${errorMessage(err)}`);
      setState({ step: "failed", message: errorMessage(err) });
    }
  };

  const install = async (target: string) => {
    setState({ step: "installing", version: target, progress: null });
    logUi("info", `update install started (version=${target})`);
    try {
      await api.installUpdate((progress) => setState({ step: "installing", version: target, progress }));
      logUi("info", "update installed, relaunching");
      await api.relaunch();
    } catch (err) {
      logUi("error", `update install failed: ${errorMessage(err)}`);
      setState({ step: "failed", message: errorMessage(err) });
    }
  };

  const pct = state.step === "installing" ? percent(state.progress) : null;

  return (
    <section className="flex flex-col gap-4">
      <h2 className="text-base font-semibold">Updates</h2>
      <p className="text-muted-foreground">
        Version <span className="text-foreground tabular">{version}</span>
      </p>
      {state.step === "checking" && <p className="text-muted-foreground">Checking for updates</p>}
      {state.step === "checked" && !state.info.available && <p>You have the latest version.</p>}
      {state.step === "checked" && state.info.available && <p>Version {state.info.version} is available.</p>}
      {state.step === "failed" && <p className="text-destructive">{state.message}</p>}
      {state.step === "installing" && (
        <div className="flex flex-col gap-2">
          <span className="text-caption tabular">
            {pct == null ? `Downloading version ${state.version}` : `Downloading version ${state.version} (${pct}%)`}
          </span>
          <Progress value={pct ?? 0} aria-label="Update download" className="h-1.5" />
        </div>
      )}
      <div className="flex gap-2">
        {state.step === "checked" && state.info.available ? (
          <Button variant="outline" disabled={writing} onClick={() => state.info.available && install(state.info.version)}>
            Install and restart
          </Button>
        ) : (
          <Button
            variant="outline"
            disabled={state.step === "checking" || state.step === "installing"}
            onClick={check}
          >
            Check for updates
          </Button>
        )}
      </div>
    </section>
  );
}
