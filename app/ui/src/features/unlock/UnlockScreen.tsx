import { useQuery } from "@tanstack/react-query";
import { useState, type FormEvent } from "react";
import { Brand } from "@/components/Brand";
import { Field } from "@/components/Field";
import { FormError } from "@/components/FormError";
import { TitleBlock } from "@/components/TitleBlock";
import { Button } from "@/components/ui/button";
import { Input } from "@/components/ui/input";
import { api, logUi } from "@/lib/api";
import { errorMessage, toCommandError } from "@/lib/errors";
import { displayHost } from "@/lib/format";
import { NO_SIGN_IN_HINT } from "@/lib/hints";
import { keys } from "@/lib/queries";
import type { OfflineInfo } from "@/lib/types";

type Props = {
  serverUrl: string;
  offline: OfflineInfo | null;
  onUnlocked: () => void;
};

export function UnlockScreen({ serverUrl, offline, onUnlocked }: Props) {
  const info = useQuery({ queryKey: keys.unlockInfo, queryFn: api.unlockInfo });
  const [recovery, setRecovery] = useState(false);
  const [secret, setSecret] = useState("");
  const [webdav, setWebdav] = useState("");
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  const encrypted = info.data?.encrypted;
  const askSecret = encrypted !== false;
  const askWebdav = info.data?.needsWebdavPassword ?? false;
  const banner = info.data?.offline ?? offline;

  const submit = async (e: FormEvent) => {
    e.preventDefault();
    if (askSecret && !secret && (encrypted === true || recovery)) {
      return setError(recovery ? "Enter your recovery key." : "Enter your passphrase.");
    }
    setError(null);
    setBusy(true);
    logUi("info", `unlock submitted (recovery=${recovery})`);
    try {
      await api.unlock({
        secret: askSecret && secret ? secret : null,
        webdavPassword: askWebdav ? webdav : null,
        recovery,
      });
      logUi("info", "unlock done");
      setSecret("");
      setWebdav("");
      onUnlocked();
    } catch (err) {
      const cmdErr = toCommandError(err);
      logUi("warn", `unlock failed (code=${cmdErr.code})`);
      setError(errorMessage(cmdErr));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="flex h-full items-center justify-center overflow-y-auto p-8">
      <form onSubmit={submit} className="flex w-full max-w-[400px] flex-col gap-5" noValidate>
        <Brand />
        <TitleBlock title="Unlock Waystone">
          {serverUrl && <span className="font-mono text-caption break-all">{displayHost(serverUrl)}</span>}
        </TitleBlock>

        {banner && (
          <div role="alert" className="flex flex-col gap-2 rounded-lg border border-input bg-field p-4">
            <span className="font-medium text-warning">{banner.headline}</span>
            <span className="text-caption text-muted-foreground">{banner.detail}</span>
            <div>
              <Button type="button" variant="outline" size="sm" onClick={() => info.refetch()} disabled={info.isFetching}>
                Try again
              </Button>
            </div>
          </div>
        )}

        {info.isError && <p className="text-caption text-destructive">{errorMessage(info.error)}</p>}

        {askSecret && (
          <Field
            id="unlock-secret"
            label={recovery ? "Recovery key" : "Passphrase"}
            hint={encrypted == null && !recovery ? "Leave it empty if the server is not encrypted." : undefined}
          >
            <Input
              id="unlock-secret"
              type={recovery ? "text" : "password"}
              value={secret}
              onChange={(e) => setSecret(e.target.value)}
              className={recovery ? "font-mono text-caption" : undefined}
              autoComplete="off"
              spellCheck={false}
              autoFocus
            />
          </Field>
        )}
        {askWebdav && (
          <Field id="unlock-webdav" label="WebDAV password" hint={NO_SIGN_IN_HINT}>
            <Input id="unlock-webdav" type="password" value={webdav} onChange={(e) => setWebdav(e.target.value)} />
          </Field>
        )}
        <FormError message={error} />
        <Button type="submit" size="lg" disabled={busy}>
          Unlock
        </Button>
        {askSecret && (
          <button
            type="button"
            className="self-start text-caption text-link underline-offset-4 hover:underline focus-visible:outline-2 focus-visible:outline-ring"
            onClick={() => {
              setRecovery((r) => !r);
              setSecret("");
              setError(null);
            }}
          >
            {recovery ? "Use passphrase instead" : "Use recovery key instead"}
          </button>
        )}
      </form>
    </div>
  );
}
