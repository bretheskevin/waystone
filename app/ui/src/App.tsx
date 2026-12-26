import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { MainLayout } from "@/features/shell/MainLayout";
import { useSelection } from "@/features/shell/selection";
import { SetupWizard } from "@/features/setup/SetupWizard";
import { UnlockScreen } from "@/features/unlock/UnlockScreen";
import { api, logUi, onLocked } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { keys, useAppInfo } from "@/lib/queries";
import { Button } from "@/components/ui/button";

type Override = { screen: "unlock"; serverUrl?: string } | null;

export default function App() {
  const qc = useQueryClient();
  const info = useAppInfo();
  const { setSelected } = useSelection();
  const [override, setOverride] = useState<Override>(null);

  const needsRestore = !!info.data?.configured && !info.data.unlocked && !override;
  const restore = useQuery({
    queryKey: keys.sessionRestore,
    queryFn: api.sessionRestore,
    enabled: needsRestore,
    staleTime: Infinity,
  });

  useEffect(
    () =>
      onLocked(() => {
        logUi("warn", "backend reported locked, showing unlock");
        setOverride({ screen: "unlock" });
      }),
    [],
  );

  useEffect(() => {
    if (restore.data?.unlocked) {
      logUi("info", "session restored from keychain");
      qc.invalidateQueries({ queryKey: keys.appInfo });
    }
  }, [restore.data, qc]);

  const lock = () => {
    setSelected(null);
    setOverride({ screen: "unlock" });
    qc.removeQueries({ queryKey: keys.unlockInfo });
  };

  const unlocked = () => {
    setOverride(null);
    qc.removeQueries({ queryKey: keys.sessionRestore });
    qc.invalidateQueries();
  };

  if (info.isPending) return <div className="h-full" aria-busy="true" />;
  if (info.isError) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-4 p-8 text-center">
        <p className="text-destructive">Waystone could not start. {errorMessage(info.error)}</p>
        <Button variant="outline" onClick={() => info.refetch()}>
          Try again
        </Button>
      </div>
    );
  }

  const app = info.data;
  if (override?.screen === "unlock") {
    return (
      <UnlockScreen serverUrl={override.serverUrl ?? app.serverUrl} offline={null} onUnlocked={unlocked} />
    );
  }
  if (!app.configured) {
    return (
      <SetupWizard
        onDone={unlocked}
        onVaultExists={(serverUrl) => {
          logUi("info", "setup found an existing vault, switching to unlock");
          setOverride({ screen: "unlock", serverUrl });
        }}
      />
    );
  }
  if (!app.unlocked) {
    if (restore.isPending) return <div className="h-full" aria-busy="true" />;
    return <UnlockScreen serverUrl={app.serverUrl} offline={restore.data?.offline ?? null} onUnlocked={unlocked} />;
  }
  return <MainLayout serverUrl={app.serverUrl} onSessionCleared={lock} />;
}
