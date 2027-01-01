import { useQuery, useQueryClient } from "@tanstack/react-query";
import { useEffect, useState } from "react";
import { MainLayout } from "@/features/shell/MainLayout";
import { useSelection } from "@/features/shell/selection";
import { SetupWizard } from "@/features/setup/SetupWizard";
import { UserStep } from "@/features/setup/UserStep";
import { SignInScreen } from "@/features/signin/SignInScreen";
import { api, logUi, onLocked } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { keys, useAppInfo } from "@/lib/queries";
import { Button } from "@/components/ui/button";

type Override = { screen: "signIn" } | null;

function Busy() {
  return <div className="h-full" aria-busy="true" />;
}

export default function App() {
  const qc = useQueryClient();
  const info = useAppInfo();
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
        logUi("warn", "backend reported signed out, showing sign in");
        setOverride({ screen: "signIn" });
      }),
    [],
  );

  const signOut = () => {
    useSelection.getState().setSelected(null);
    setOverride({ screen: "signIn" });
    qc.removeQueries({ queryKey: keys.signInInfo });
  };

  const signedIn = () => {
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
  if (override?.screen === "signIn") {
    return <SignInScreen serverUrl={app.serverUrl} offline={null} onSignedIn={signedIn} />;
  }
  if (!app.configured) {
    return <SetupWizard onDone={signedIn} />;
  }
  if (!app.unlocked) {
    // A restored session waits for the refreshed app info instead of flashing the sign-in form.
    if (restore.isPending || restore.data?.unlocked) return <Busy />;
    return <SignInScreen serverUrl={app.serverUrl} offline={restore.data?.offline ?? null} onSignedIn={signedIn} />;
  }
  // Signed in, but nothing syncs before a user (save space) on the server is picked.
  if (!app.user) return <UserStep onDone={signedIn} />;
  return <MainLayout serverUrl={app.serverUrl} onSessionCleared={signOut} />;
}
