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

function Busy() {
  return <div className="h-full" aria-busy="true" />;
}

export default function App() {
  const qc = useQueryClient();
  const info = useAppInfo();
  const setSelected = useSelection((s) => s.setSelected);
  const [override, setOverride] = useState<Override>(null);

  const needsRestore = !!info.data?.configured && !info.data.unlocked && !override;
  const restore = useQuery({
    queryKey: keys.sessionRestore,
    queryFn: async () => {
      const session = await api.sessionRestore();
      if (session.unlocked) {
        logUi("info", "session restored from keychain");
        qc.invalidateQueries({ queryKey: keys.appInfo });
      }
      return session;
    },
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

  if (info.isPending) return <Busy />;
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
    // A restored session waits for the refreshed app info instead of flashing the unlock form.
    if (restore.isPending || restore.data?.unlocked) return <Busy />;
    return <UnlockScreen serverUrl={app.serverUrl} offline={restore.data?.offline ?? null} onUnlocked={unlocked} />;
  }
  return <MainLayout serverUrl={app.serverUrl} onSessionCleared={lock} />;
}
